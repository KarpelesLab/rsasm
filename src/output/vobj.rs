//! VOBJ v1 relocatable objects. See the vasm manual's "VOBJ Output Module"
//! for the file layout and vobjdump.h for symbol and relocation flags.
//! Version 1 uses the original number encoding supported by older vlink.
//! Instruction bytes retain the target byte order. Metadata is little-endian.
use super::{Format, OutputError};
use crate::arch::{Architecture, Endian};
use crate::assembler::{Assembler, Relocation};
use crate::expr::{ExprKind, ExprRef, UnOp};
use crate::reloc::RelocDesc;
use crate::section::{FieldEncoding, FixupKind, SectionId, SectionKind};
use crate::symbol::{Binding, SymType, SymbolId, SymbolValue, Visibility};

#[derive(PartialEq, Eq, Clone, Copy)]
struct Cpu {
    name: &'static str,
    // Number of octets per target address unit. Sunplus addresses words.
    unit: u8,
    address: u8,
}

fn cpu(arch: &dyn Architecture) -> Option<Cpu> {
    let name = match arch.name() {
        "6502" | "65sc02" | "r65c02" | "4510" | "6502dtv" | "65ce02" | "65c02" | "45gs02"
        | "huc6280" | "65802" | "65816" => "6502",
        "z80" | "gbz80" | "z180" | "rcm2k" | "rcm3k" | "rcm4k" | "i8080" | "i8085" => "z80",
        "6800" | "6801" | "6803" | "68hc11" => "6800",
        "6809" | "6309" | "turbo9" | "konami2" | "konami2ext" | "68hc12" => "6809",
        "jaguar-gpu" | "jaguar-dsp" => "jagrisc",
        "unsp" | "unsp11" => "unsp",
        "8052" => "8051",
        n @ ("pdp11" | "spc700" | "sweet16" | "tr3200" | "8051" | "78k0") => n,
        _ => return None,
    };
    let unit = if name == "unsp" { 2 } else { 1 };
    Some(Cpu {
        name,
        unit,
        address: arch.pointer_bytes(&arch.initial_state()) / unit,
    })
}

/// Whether the backend can describe its addresses with VOBJ relocations.
pub fn supports(arch: &dyn Architecture) -> bool {
    cpu(arch).is_some()
}

// A record carries a mask of the source address bits that the linker
// places in the low bits of the specified byte or word. Zero internally
// denotes an unmasked relocation, written as -1 on disk.
pub(crate) fn relocate(
    asm: &mut Assembler,
    section: SectionId,
    fi: usize,
    offset: u64,
    e: ExprRef,
    k: &FixupKind,
    out: &mut Vec<Relocation>,
) {
    let span = asm.exprs.span(e);
    let arch = asm.frag_arch(section.0 as usize, fi).0;
    let Some(target) = cpu(arch).filter(|&t| Some(t) == cpu(asm.target())) else {
        asm.diags
            .error(span, "this reference needs a different VOBJ target");
        return;
    };
    let endian = arch.endian();
    let unit = target.unit;
    if k.size == 0
        || k.size > 4
        || !k.size.is_multiple_of(unit)
        || !offset.is_multiple_of(unit.into())
        || k.always_reloc
        || k.pc_align > 1
        || asm.find_modifier(e).is_some()
    {
        asm.diags.error(span, "this field has no VOBJ relocation");
        return;
    }
    let (inner, mask) = match asm.exprs.get(e).kind {
        ExprKind::Unary(op, inner) if k.size == 1 && !k.pcrel => match op {
            UnOp::Low => (inner, 0xff),
            UnOp::High => (inner, 0xff00),
            UnOp::Bank => (inner, 0xff0000),
            _ => (e, 0),
        },
        _ => (e, 0),
    };
    let v = match asm.eval(inner) {
        Ok(v) => v,
        Err(err) => {
            asm.diags.emit(err.into_diagnostic());
            return;
        }
    };
    let (Some(symbol), None) = (v.plus, v.minus) else {
        asm.diags.error(
            span,
            "VOBJ requires a symbol plus a constant for this relocation",
        );
        return;
    };
    let mut addend = v.addend;
    if k.pcrel {
        addend = addend.wrapping_sub(i64::from(k.adjust));
    }
    // Refer to a section for local labels, including anonymous labels.
    // Refer to imports and exported definitions by name.
    let symbol = if asm.symbols.get(symbol).binding == Binding::Local
        && let Some((sec, at)) = asm.symbol_target_section(symbol)
    {
        if !at.is_multiple_of(unit.into()) {
            asm.diags
                .error(span, "the target label is between addressable words");
            return;
        }
        addend = addend.wrapping_add((at / u64::from(unit)) as i64);
        asm.section_symbol(sec)
    } else {
        asm.symbols.get_mut(symbol).used = true;
        symbol
    };
    let mut emit = |relative: u8, size: u8, kind| {
        let mut desc = RelocDesc::of(k);
        desc.size = size;
        out.push(Relocation {
            section,
            offset: offset + u64::from(relative),
            symbol: Some(symbol),
            addend,
            kind,
            desc,
        });
    };
    match k.encoding {
        FieldEncoding::Whole if k.accepts.is_none() => emit(0, k.size, mask),
        FieldEncoding::Parts(parts) if !k.pcrel && mask == 0 => {
            for part in parts.iter().filter(|p| p.width != 0) {
                let size = part.width.div_ceil(8 * unit) * unit;
                let byte = part.destination / 8;
                if !part.destination.is_multiple_of(8 * unit) || byte + size > k.size {
                    asm.diags.error(span, "VOBJ cannot place this split field");
                    return;
                }
                let at = if endian == Endian::Big {
                    k.size - size - byte
                } else {
                    byte
                };
                emit(at, size, (part.mask() << part.source) as u32);
            }
        }
        _ => asm
            .diags
            .error(span, "cannot represent this instruction field in VOBJ"),
    }
}

fn unsupported(message: impl Into<String>) -> OutputError {
    OutputError::Unsupported(message.into())
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn string(&mut self, name: &str) -> Result<(), OutputError> {
        if name.as_bytes().contains(&0) {
            return Err(unsupported("VOBJ names cannot contain NUL bytes"));
        }
        self.0.extend_from_slice(name.as_bytes());
        self.0.push(0);
        Ok(())
    }

    fn num(&mut self, n: i64) -> Result<(), OutputError> {
        if (0..128).contains(&n) {
            self.0.push(n as u8);
        } else if (i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&n) {
            self.0.push(0x84);
            self.0.extend_from_slice(&(n as u32).to_le_bytes());
        } else {
            return Err(unsupported(format!(
                "value {n} exceeds the 32-bit VOBJ range"
            )));
        }
        Ok(())
    }

    fn units(&mut self, bytes: u64, unit: u8) -> Result<(), OutputError> {
        let unit = u64::from(unit);
        if !bytes.is_multiple_of(unit) {
            return Err(unsupported(
                "VOBJ size or position is between addressable words",
            ));
        }
        self.num(i64::try_from(bytes / unit).map_err(|_| unsupported("VOBJ offset too large"))?)
    }

    fn symbol(&mut self, asm: &Assembler, id: SymbolId, unit: u8) -> Result<(), OutputError> {
        let s = asm.symbols.get(id);
        let name = asm.interner.get(s.name);
        if s.visibility != Visibility::Default {
            return Err(unsupported(format!(
                "VOBJ cannot represent visibility of `{name}`"
            )));
        }
        self.string(name)?;
        let mut flags = match s.ty {
            SymType::Func => 2,
            SymType::Object => 1,
            SymType::NoType => 0,
            _ => {
                return Err(unsupported(format!(
                    "unsupported VOBJ symbol type for `{name}`"
                )));
            }
        };
        flags |= match s.binding {
            Binding::Global => 8,
            Binding::Weak => 64,
            Binding::Local => 0,
        };
        let size = asm.symbol_size(id).unwrap_or(0);
        let size = u64::try_from(size).map_err(|_| unsupported("negative VOBJ symbol size"))?;
        if let Some((sec, at)) = asm.symbol_target_section(id) {
            self.num(1)?;
            self.num(flags)?;
            self.num(i64::from(sec.0) + 1)?;
            self.units(at, unit)?;
        } else {
            let (kind, value) = match s.value {
                SymbolValue::Undefined => (2, 0),
                SymbolValue::Common { size, align } => {
                    self.num(2)?;
                    self.num(flags | 32)?;
                    self.num(0)?;
                    self.units(align.max(unit.into()), unit)?;
                    return self.units(size, unit);
                }
                _ => (
                    3,
                    asm.symbol_number(id).ok_or_else(|| {
                        unsupported(format!(
                            "cannot represent the definition of `{name}` in VOBJ"
                        ))
                    })?,
                ),
            };
            self.num(kind)?;
            self.num(flags)?;
            self.num(0)?;
            self.num(value)?;
        }
        self.units(size, unit)
    }

    fn relocation(
        &mut self,
        r: &Relocation,
        indices: &[usize],
        endian: Endian,
        unit: u8,
    ) -> Result<(), OutputError> {
        let symbol = r
            .symbol
            .and_then(|id| indices.get(id.0 as usize))
            .copied()
            .unwrap_or(0);
        if symbol == 0 {
            return Err(unsupported("VOBJ relocation is missing its symbol"));
        }
        let field = u32::from(r.desc.size) * 8;
        let bits = if r.kind == 0 {
            field
        } else {
            r.kind.count_ones()
        };
        if bits > field || field > 32 || bits == 0 {
            return Err(unsupported("invalid VOBJ relocation width"));
        }
        self.num(if r.desc.pcrel { 2 } else { 1 })?;
        self.units(r.offset, unit)?;
        // vlink counts the first bit from the least significant end
        // for little-endian targets and the most significant end for big.
        self.num(if endian == Endian::Big {
            i64::from(field - bits)
        } else {
            0
        })?;
        self.num(i64::from(bits))?;
        self.num(if r.kind == 0 { -1 } else { i64::from(r.kind) })?;
        self.num(r.addend)?;
        self.num(symbol as i64)
    }
}

/// Builds a VOBJ object. Assemble with [`Format::Vobj`] so layout can
/// preserve address selectors and split instruction fields.
pub fn build(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    if !asm.options.relocatable || asm.options.format != Format::Vobj {
        return Err(unsupported(
            "VOBJ requires relocatable layout with Format::Vobj",
        ));
    }
    if asm.diags.has_errors() {
        return Err(unsupported("cannot emit VOBJ after assembly errors"));
    }
    let arch = asm.target();
    let cpu =
        cpu(arch).ok_or_else(|| unsupported(format!("no VOBJ writer for `{}`", arch.name())))?;
    let unit = cpu.unit;
    let mut by_section = vec![Vec::new(); asm.sections.len()];
    let mut indices = vec![0usize; asm.symbols.len()];
    let mut symbols = Vec::new();
    for r in &asm.relocs {
        by_section[r.section.0 as usize].push(r);
    }
    // The first N symbols are the N sections, even those with no references.
    let sections = asm.sections.len();
    for (id, s) in asm.symbols.iter() {
        if s.ty == SymType::Section || s.local_number.is_some() || s.ty == SymType::File {
            continue;
        }
        if s.binding == Binding::Local
            && (!s.used && !s.is_defined()
                || asm.interner.get(s.name).starts_with(".L") && s.is_defined())
        {
            continue;
        }
        symbols.push(id);
        indices[id.0 as usize] = sections + symbols.len();
    }
    let mut w = Writer::default();
    w.0.extend_from_slice(b"VOBJ");
    w.0.push(if arch.endian() == Endian::Big { 1 } else { 2 });
    w.num(i64::from(unit) * 8)?;
    w.num(cpu.address.into())?;
    w.string(cpu.name)?;
    w.num(sections as i64)?;
    w.num((sections + symbols.len()) as i64)?;
    for s in &asm.sections {
        let index = s.id.0 as usize + 1;
        if let Some(id) = s.sym {
            indices[id.0 as usize] = index;
        }
        w.string(asm.interner.get(s.name))?;
        w.num(1)?;
        w.num(3)?;
        w.num(index as i64)?;
        w.num(0)?;
        w.num(0)?;
    }
    for sym in symbols {
        w.symbol(asm, sym, unit)?;
    }
    for (s, relocs) in asm.sections.iter().zip(by_section) {
        let name = asm.interner.get(s.name);
        if s.origin.is_some()
            || s.flags.tls
            || s.flags.group
            || s.flags.merge
            || s.flags.strings
            || s.link_order.is_some()
        {
            return Err(unsupported(format!(
                "VOBJ v1 cannot represent the attributes of `{name}`"
            )));
        }
        let mut attr = String::new();
        if s.flags.alloc {
            attr.push('a');
        }
        attr.push(match s.kind {
            SectionKind::Nobits => 'u',
            SectionKind::Progbits if s.flags.exec => 'c',
            SectionKind::Progbits => 'd',
            _ => {
                return Err(unsupported(format!(
                    "unsupported section type for `{name}` in VOBJ"
                )));
            }
        });
        attr.push('r');
        if s.flags.write {
            attr.push('w');
        }
        if s.flags.exec {
            attr.push('x');
        }
        w.string(name)?;
        w.string(&attr)?;
        w.num(0)?;
        w.units(s.align.max(unit.into()), unit)?;
        w.units(s.size, unit)?;
        w.num(relocs.len() as i64)?;
        if s.kind == SectionKind::Nobits {
            w.num(0)?;
        } else {
            w.units(s.size, unit)?;
            asm.append_section(s.id, &mut w.0);
        }
        for r in relocs {
            w.relocation(r, &indices, arch.endian(), unit)?;
        }
    }
    Ok(w.0)
}
