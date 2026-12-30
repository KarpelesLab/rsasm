//! André Fachat's [o65 v1.3.1](https://github.com/fachat/o65/blob/main/fileformat.adoc)
//! object files, with bytewise relocation and zero-based segments.
use super::{Format, OutputError};
use crate::arch::Architecture;
use crate::assembler::{Assembler, Relocation};
use crate::section::SectionKind;
use crate::symbol::{Binding, SymType, SymbolValue, Visibility};

const TEXT: u8 = 2;
const DATA: u8 = 3;
const BSS: u8 = 4;
const ZP: u8 = 5;
const NATIVE: u16 = 0x8000;
const LONG: u16 = 0x2000;
const OBJECT: u16 = 0x1000;

fn cpu(arch: &dyn Architecture) -> Option<u16> {
    // Appendix A.3 reserves the Rockwell bit operations for CPU2 = 1.
    Some(match arch.name() {
        "6502" => 0,
        "65c02" | "r65c02" => 0x10,
        "65sc02" => 0x20,
        "65ce02" => 0x30,
        "65802" | "65816" => NATIVE,
        _ => return None,
    })
}

/// Whether the architecture has a defined 6502-family o65 CPU code.
pub fn supports(arch: &dyn Architecture) -> bool {
    cpu(arch).is_some()
}

fn error(s: impl Into<String>) -> OutputError {
    OutputError::Unsupported(s.into())
}

#[derive(Clone, Copy)]
struct Address {
    // Segment 0 means an import index. Segment 1 means an absolute export.
    segment: u8,
    value: u32,
}

#[derive(Default)]
struct Segment<'a> {
    size: u32,
    bytes: Vec<u8>,
    relocs: Vec<(u32, &'a Relocation)>,
}

struct Writer {
    bytes: Vec<u8>,
    width: usize,
}

impl Writer {
    fn number(&mut self, n: u32) {
        debug_assert!(self.width == 4 || n <= 0xffff);
        self.bytes.extend_from_slice(&n.to_le_bytes()[..self.width]);
    }

    fn name(&mut self, s: &str) -> Result<(), OutputError> {
        if s.is_empty() || s.as_bytes().contains(&0) {
            return Err(error("o65 needs nonempty symbol names without NUL bytes"));
        }
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        Ok(())
    }

    fn relocate(
        &mut self,
        seg: &mut Segment<'_>,
        symbols: &[Option<Address>],
        native: bool,
    ) -> Result<(), OutputError> {
        // §2.6.4. The first entry measures from segment base minus one.
        let mut previous = None;
        let mut end = 0;
        seg.relocs.sort_unstable_by_key(|e| e.0);
        for &(offset, r) in &seg.relocs {
            let Address { segment, value } = r
                .symbol
                .and_then(|s| symbols[s.0 as usize])
                .ok_or_else(|| error("missing o65 relocation target"))?;
            if r.desc.pcrel {
                return Err(error(
                    "o65 requires relative branches to resolve in their own section",
                ));
            }
            let (kind, shift) = match (r.desc.size, r.kind) {
                (1, 0 | 0xff) => (0x20, 0),            // LOW
                (1, 0xff00) => (0x40, 8),              // HIGH
                (2, 0 | 0xffff) => (0x80, 0),          // WORD
                (1, 0xff0000) if native => (0xa0, 16), // SEG
                (3, 0) if native => (0xc0, 0),         // SEGADR
                _ => {
                    return Err(error(
                        "no o65 relocation for this address width or selector",
                    ));
                }
            };
            if offset < end {
                return Err(error("overlapping o65 relocations"));
            }
            end = offset
                .checked_add(r.desc.size.into())
                .ok_or_else(|| error("o65 field overflow"))?;
            let field = seg
                .bytes
                .get_mut(offset as usize..end as usize)
                .ok_or_else(|| error("o65 relocation outside initialized storage"))?;
            let base = if segment == 0 { 0 } else { i64::from(value) };
            let address = base
                .checked_add(r.addend)
                .ok_or_else(|| error("o65 address overflow"))?;
            let bits = if native { 24 } else { 16 };
            if !(-(1 << (bits - 1))..(1 << bits)).contains(&address) {
                return Err(error(format!(
                    "o65 addend {address} exceeds the CPU address range"
                )));
            }
            let addr = address as u32;
            let n = field.len();
            field.copy_from_slice(&(addr >> shift).to_le_bytes()[..n]);
            // The 65816 direct register supplies the base for a direct
            // operand. Explicit <symbol still selects a relocatable byte.
            if native && segment == ZP && r.desc.size == 1 && r.kind == 0 {
                if !(0..=255).contains(&address) {
                    return Err(error("o65 direct page offset exceeds one byte"));
                }
                continue;
            }
            let mut delta = previous.map_or(offset + 1, |p| offset - p);
            previous = Some(offset);
            while delta > 254 {
                self.bytes.push(255);
                delta -= 254;
            }
            self.bytes.extend([delta as u8, kind | segment]);
            if segment == 0 {
                self.number(value);
            }
            // HIGH and SEG need the omitted bytes for carries at link time.
            self.bytes
                .extend_from_slice(&addr.to_le_bytes()[..shift / 8]);
        }
        self.bytes.push(0);
        Ok(())
    }
}

/// Write an o65 object assembled with [`Format::O65`]. Read-only sections
/// share the text segment. Writable initialized data, BSS and zero page
/// each occupy their own segment.
pub fn build(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    if !asm.options.relocatable || asm.options.format != Format::O65 {
        return Err(error("o65 requires relocatable layout with Format::O65"));
    }
    if asm.diags.has_errors() {
        return Err(error("cannot emit o65 after assembly errors"));
    }
    let mut mode = OBJECT | cpu(asm.target()).ok_or_else(|| error("unsupported o65 CPU"))?;
    let native = mode & NATIVE != 0;
    let mut segments: [Segment<'_>; 4] = Default::default();
    let mut places = Vec::with_capacity(asm.sections.len());
    let mut alignment = 1;
    for s in &asm.sections {
        let name = asm.interner.get(s.name);
        if s.origin.is_some()
            || !s.flags.alloc
            || s.flags.tls
            || s.flags.group
            || s.flags.merge
            || s.flags.strings
            || s.link_order.is_some()
            || !matches!(s.kind, SectionKind::Progbits | SectionKind::Nobits)
        {
            return Err(error(format!(
                "o65 cannot represent the attributes of `{name}`"
            )));
        }
        let segment = if s.zero_page {
            ZP
        } else if s.kind == SectionKind::Nobits {
            BSS
        } else if s.flags.write {
            DATA
        } else {
            TEXT
        };
        let seg = &mut segments[(segment - TEXT) as usize];
        let align = s.align.max(1);
        if !align.is_power_of_two() || align > 256 {
            return Err(error("o65 alignment must be a power of two up to 256"));
        }
        alignment = alignment.max(align);
        let start = u64::from(seg.size).next_multiple_of(align);
        let limit = if segment == ZP {
            256
        } else if native {
            1 << 24
        } else {
            65536
        };
        let end = start
            .checked_add(s.size)
            .filter(|&size| size <= limit)
            .ok_or_else(|| {
                error(format!(
                    "section `{name}` exceeds the o65 segment size limit"
                ))
            })?;
        places.push(Address {
            segment,
            value: start as u32,
        });
        seg.size = end as u32;
        if segment <= DATA {
            seg.bytes.resize(start as usize, 0);
            asm.append_section(s.id, &mut seg.bytes);
        } else if segment == ZP && asm.section_bytes(s.id).iter().any(|&b| b != 0) {
            return Err(error("o65 zero page cannot contain initialized data"));
        }
    }
    mode |= match alignment {
        1 => 0,
        2 => 1,
        4 => 2,
        _ => 3,
    };

    for r in &asm.relocs {
        let at = places[r.section.0 as usize];
        if at.segment > DATA {
            return Err(error("o65 cannot relocate uninitialized storage"));
        }
        let off = u32::try_from(r.offset)
            .ok()
            .and_then(|o| o.checked_add(at.value))
            .ok_or_else(|| error("o65 relocation offset overflow"))?;
        segments[(at.segment - TEXT) as usize].relocs.push((off, r));
    }

    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut symbols = vec![None; asm.symbols.len()];
    let mut long = native || segments.iter().any(|s| s.size > 0xffff);
    for (id, sym) in asm.symbols.iter() {
        if sym.ty == SymType::File {
            continue;
        }
        let name = asm.interner.get(sym.name);
        if sym.binding == Binding::Weak
            || sym.visibility != Visibility::Default
            || matches!(sym.value, SymbolValue::Common { .. })
            || sym.ty == SymType::Tls
        {
            return Err(error(format!(
                "unsupported o65 symbol attributes for `{name}`"
            )));
        }
        // Local references have already been reduced to a section symbol
        // plus an offset. Only imports and globals need their own entries.
        if sym.ty != SymType::Section && sym.binding == Binding::Local && sym.is_defined() {
            continue;
        }
        let address = if !sym.is_defined() {
            if !sym.used && sym.binding == Binding::Local {
                continue;
            }
            let n = imports.len() as u32;
            imports.push(name);
            Address {
                segment: 0,
                value: n,
            }
        } else if let Some((sec, offset)) = asm.symbol_target_section(id) {
            let base = places[sec.0 as usize];
            let value = u32::try_from(offset)
                .ok()
                .and_then(|o| base.value.checked_add(o))
                .ok_or_else(|| error(format!("o65 symbol `{name}` is out of range")))?;
            Address {
                segment: base.segment,
                value,
            }
        } else {
            let number = asm
                .symbol_number(id)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| error(format!("unsupported o65 definition of `{name}`")))?;
            Address {
                segment: 1,
                value: number,
            }
        };
        symbols[id.0 as usize] = Some(address);
        if sym.binding == Binding::Global && address.segment != 0 {
            exports.push((name, address));
            long |= address.value > 0xffff;
        }
    }
    long |= imports.len() > 0xffff || exports.len() > 0xffff;
    if long {
        mode |= LONG;
    }
    let mut w = Writer {
        bytes: b"\x01\x00o65\x00".to_vec(),
        width: if long { 4 } else { 2 },
    };
    w.bytes.extend(mode.to_le_bytes());
    for seg in &segments {
        w.number(0);
        w.number(seg.size);
    }
    w.number(0); // stack requirement unknown
    w.bytes.push(0); // no optional headers
    // Reserve the file payload before appending the import and relocation
    // tables. The relocation pass writes each addend into its segment.
    let start = w.bytes.len();
    let data = start + segments[0].bytes.len();
    let end = data + segments[1].bytes.len();
    w.bytes.resize(end, 0);
    w.number(imports.len() as u32);
    for name in imports {
        w.name(name)?;
    }
    w.relocate(&mut segments[0], &symbols, native)?;
    w.relocate(&mut segments[1], &symbols, native)?;
    w.bytes[start..data].copy_from_slice(&segments[0].bytes);
    w.bytes[data..end].copy_from_slice(&segments[1].bytes);
    w.number(exports.len() as u32);
    for (name, addr) in exports {
        w.name(name)?;
        w.bytes.push(addr.segment);
        w.number(addr.value);
    }
    Ok(w.bytes)
}
