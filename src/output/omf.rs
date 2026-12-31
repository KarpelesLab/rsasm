//! Intel/Microsoft OMF-86 objects, including the 32-bit extensions in
//! [TIS Portable Formats 1.1](https://refspecs.linuxfoundation.org/elf/TIS1.1.pdf),
//! Relocatable Object Module Format. Record and table indices are distinct
//! from section and symbol IDs. All numbers except indices and LOCAT are
//! little endian.
use super::{Format, OutputError};
use crate::arch::Architecture;
use crate::assembler::{Assembler, Relocation};
use crate::expr::{ExprKind, ExprRef};
use crate::intern::Name;
use crate::lexer::Dialect;
use crate::nasm::omf::Segment;
use crate::reloc::{RelocClass, RelocDesc};
use crate::section::{FieldEncoding, FixupKind, FragKind, Section, SectionId, SectionKind};
use crate::symbol::{Binding, SymbolId, SymbolValue, Visibility};
use std::collections::HashMap;

type Result<T> = std::result::Result<T, OutputError>;
fn error(s: impl Into<String>) -> OutputError {
    OutputError::Unsupported(s.into())
}

/// The 16-bit and 32-bit x86 backends can produce OMF.
pub fn supports(arch: &dyn Architecture) -> bool {
    matches!(arch.name(), "i8086" | "i386")
}

/// Keep the actual label until all SEGDEF and GRPDEF indices are known.
/// For WRT the subtrahend supplies the requested frame of reference.
pub(crate) fn relocate(
    asm: &mut Assembler,
    section: SectionId,
    offset: u64,
    e: ExprRef,
    k: &FixupKind,
    out: &mut Vec<Relocation>,
) {
    let span = asm.exprs.span(e);
    if !matches!(k.size, 1 | 2 | 4)
        || !matches!(k.encoding, FieldEncoding::Whole)
        || !matches!(k.class, RelocClass::Plain | RelocClass::Branch)
        || k.always_reloc
    {
        asm.diags.error(span, "no OMF relocation for this field");
        return;
    }
    let mut desc = RelocDesc::of(k);
    let mut selector = false;
    if let Some(m) = asm.find_modifier(e) {
        let ExprKind::Modifier(_, inner) = asm.exprs.get(e).kind else {
            asm.diags.error(
                span,
                "an OMF relocation operator must apply to the whole operand",
            );
            return;
        };
        let op = asm.interner.get(m);
        if asm.find_modifier(inner).is_some() || k.pcrel {
            asm.diags
                .error(span, "invalid OMF selector or frame expression");
            return;
        }
        if op == "\0seg" {
            selector = true;
        } else if let Some(frame) = op.strip_prefix("\0wrt:")
            && let Some(name) = asm.interner.lookup(frame)
        {
            desc.subtrahend = Some(asm.symbols.intern(name, span));
        } else {
            asm.diags.error(span, "unsupported OMF relocation modifier");
            return;
        }
    }
    let value = match asm.eval(e) {
        Ok(value) => value,
        Err(err) => {
            asm.diags.emit(err.into_diagnostic());
            return;
        }
    };
    let mut addend = value.addend;
    if let Some(minus) = value.minus {
        // A difference against a local label is a self-relative field.
        // Move the reference point to the end of the field for FIXUPP.
        let Some((_, at)) = asm.symbol_target_section(minus).filter(|(base, _)| {
            *base == section && !k.pcrel && !selector && desc.subtrahend.is_none()
        }) else {
            asm.diags
                .error(span, "OMF can only subtract a label in the current segment");
            return;
        };
        let Ok(delta) = i64::try_from(
            i128::from(offset) + i128::from(k.size) - i128::from(at) + i128::from(addend),
        ) else {
            asm.diags
                .error(span, "OMF offset difference exceeds 64 bits");
            return;
        };
        addend = delta;
        desc.pcrel = true;
    }
    let Some(symbol) = value.plus else {
        asm.diags.error(
            span,
            "an OMF relocation requires one symbol plus a constant",
        );
        return;
    };
    let direct = asm
        .nasm
        .omf
        .selectors
        .contains(&asm.symbols.get(symbol).name);
    if direct && (selector || desc.subtrahend.is_some() || desc.pcrel) {
        asm.diags.error(
            span,
            "expected an offset, found a segment or group selector",
        );
        return;
    }
    if (selector || direct) && k.size != 2 {
        asm.diags
            .error(span, "an OMF segment selector requires a 16-bit field");
        return;
    }
    asm.symbols.get_mut(symbol).used = true;
    out.push(Relocation {
        section,
        offset,
        symbol: Some(symbol),
        kind: u32::from(selector || direct),
        addend: if selector { 0 } else { addend },
        desc,
    });
}

// Keep even the record header and checksum inside the 1024 byte limit.
const MAX_BODY: usize = 1020;
fn record(out: &mut Vec<u8>, kind: u8, body: &[u8]) -> Result<()> {
    if body.len() > MAX_BODY {
        return Err(error("OMF record exceeds 1024 bytes"));
    }
    let start = out.len();
    out.push(kind);
    out.extend_from_slice(&((body.len() + 1) as u16).to_le_bytes());
    out.extend_from_slice(body);
    let sum = out[start..].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    out.push(sum.wrapping_neg());
    Ok(())
}

fn number(out: &mut Vec<u8>, v: u32, wide: bool) {
    out.extend_from_slice(&v.to_le_bytes()[..if wide { 4 } else { 2 }]);
}

fn index(out: &mut Vec<u8>, i: u16) {
    if i < 128 {
        out.push(i as u8);
    } else {
        out.extend_from_slice(&(i | 0x8000).to_be_bytes());
    }
}

fn next(len: usize) -> Result<u16> {
    if len >= 0x7fff {
        return Err(error("OMF index exceeds 32767"));
    }
    Ok(len as u16 + 1)
}

fn string(out: &mut Vec<u8>, name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 255 || name.as_bytes().contains(&0) {
        return Err(error("OMF names must contain 1 to 255 non-NUL bytes"));
    }
    out.push(name.len() as u8);
    out.extend_from_slice(name.as_bytes());
    Ok(())
}

/// COMDEF numeric leaves, including the single-byte encoding of 128.
fn communal(out: &mut Vec<u8>, n: u64) -> Result<()> {
    let (tag, width) = match n {
        0..=128 => {
            out.push(n as u8);
            return Ok(());
        }
        129..=65535 => (0x81, 2),
        65536..=0xffffff => (0x84, 3),
        0x1000000..=0x7fffffff => (0x88, 4),
        _ => return Err(error("OMF common allocation exceeds 2 GiB - 1")),
    };
    out.push(tag);
    out.extend_from_slice(&n.to_le_bytes()[..width]);
    Ok(())
}

#[derive(Copy, Clone)]
struct Target {
    // 0=SEGDEF, 1=GRPDEF, 2=EXTDEF or COMDEF. The same codes choose a frame.
    method: u8,
    id: u16,
}

struct Def<'a> {
    section: &'a Section,
    attributes: Segment,
    group: u16,
    relocs: Vec<&'a Relocation>,
}

struct Module<'a> {
    asm: &'a Assembler,
    defs: Vec<Def<'a>>,
    segments: Vec<u16>,
    selectors: HashMap<Name, Target>,
    externals: HashMap<SymbolId, u16>,
    bytes: Vec<u8>,
}

impl<'a> Module<'a> {
    fn segment(&self, sec: SectionId) -> Result<u16> {
        self.segments
            .get(sec.0 as usize)
            .copied()
            .filter(|&s| s != 0)
            .ok_or_else(|| error("missing OMF segment"))
    }

    fn selector(&self, n: Name) -> Result<Target> {
        self.selectors.get(&n).copied().ok_or_else(|| {
            error(format!(
                "unknown OMF segment or group `{}`",
                self.asm.interner.get(n)
            ))
        })
    }

    /// Microsoft IMPDEF and EXPDEF subrecords, TIS OMF 1.1, pp. 15–16.
    fn dlls(&mut self) -> Result<()> {
        use crate::nasm::omf::Entry;
        use std::collections::HashSet;
        let asm = self.asm;
        let mut imports = HashSet::new();
        let mut body = Vec::new();
        for import in &asm.nasm.omf.imports {
            let sym = asm.symbols.get(import.symbol);
            let name = asm.interner.get(sym.name);
            if !asm.nasm.externs.contains(&sym.name) || sym.is_defined() {
                return Err(error(format!(
                    "OMF import `{name}` must be declared EXTERN"
                )));
            }
            if !imports.insert(import.symbol) {
                return Err(error(format!("duplicate OMF import `{name}`")));
            }
            body.clear();
            body.extend_from_slice(&[
                0xc0,
                0xa0,
                1,
                u8::from(matches!(import.entry, Entry::Ordinal(_))),
            ]);
            string(&mut body, name)?;
            string(&mut body, asm.interner.get(import.module))?;
            match import.entry {
                Entry::Ordinal(n) => body.extend_from_slice(&n.to_le_bytes()),
                Entry::Name(n) if n == sym.name => body.push(0),
                Entry::Name(n) => string(&mut body, asm.interner.get(n))?,
            }
            record(&mut self.bytes, 0x88, &body)?;
        }
        let mut names = HashSet::new();
        let mut ordinals = HashSet::new();
        for export in &asm.nasm.omf.exports {
            let sym = asm.symbols.get(export.symbol);
            let name = asm.interner.get(sym.name);
            let external = asm.interner.get(export.public);
            if sym.binding != Binding::Global
                || matches!(
                    sym.value,
                    SymbolValue::Undefined | SymbolValue::Common { .. }
                )
            {
                return Err(error(format!(
                    "OMF export `{name}` needs a GLOBAL definition"
                )));
            }
            if !names.insert(export.public) || export.ordinal.is_some_and(|n| !ordinals.insert(n)) {
                return Err(error(format!(
                    "duplicate OMF export name or ordinal for `{external}`"
                )));
            }
            body.clear();
            let flags = export.flags | if export.ordinal.is_some() { 0x80 } else { 0 };
            body.extend_from_slice(&[0xc0, 0xa0, 2, flags]);
            string(&mut body, external)?;
            if sym.name == export.public {
                body.push(0);
            } else {
                string(&mut body, name)?;
            }
            if let Some(n) = export.ordinal {
                body.extend_from_slice(&n.to_le_bytes());
            }
            record(&mut self.bytes, 0x88, &body)?;
        }
        Ok(())
    }

    fn definitions(&mut self) -> Result<()> {
        let asm = self.asm;
        let meta = &asm.nasm.omf;
        let mut names = HashMap::new();
        let mut body = vec![0]; // LNAMES #1 is the empty overlay or class.
        let mut intern = |n: Name| -> Result<()> {
            if names.contains_key(&n) {
                return Ok(());
            }
            let text = asm.interner.get(n);
            let i = next(names.len() + 1)?;
            names.insert(n, i);
            if body.len() + text.len() + 1 > MAX_BODY {
                record(&mut self.bytes, 0x96, &body)?;
                body.clear();
            }
            string(&mut body, text)
        };
        for s in &asm.sections {
            if !s.explicit && s.frags.is_empty() && s.sym.is_none() && asm.sections.len() > 1 {
                continue;
            }
            if s.origin.is_some()
                || s.flags.tls
                || s.flags.group
                || s.flags.merge
                || s.flags.strings
                || s.link_order.is_some()
                || !matches!(s.kind, SectionKind::Progbits | SectionKind::Nobits)
            {
                return Err(error(format!(
                    "unsupported OMF attributes for `{}`",
                    asm.interner.get(s.name)
                )));
            }
            let attributes = meta.segments.get(&s.id).copied().unwrap_or(Segment {
                wide: asm.target().name() == "i386",
                class: None,
                overlay: None,
                absolute: None,
                combine: 2,
            });
            intern(s.name)?;
            if let Some(c) = attributes.class {
                intern(c)?;
            }
            if let Some(o) = attributes.overlay {
                intern(o)?;
            }
            let id = next(self.defs.len())?;
            self.selectors.insert(s.name, Target { method: 0, id });
            self.segments[s.id.0 as usize] = id;
            self.defs.push(Def {
                section: s,
                attributes,
                group: 0,
                relocs: Vec::new(),
            });
        }
        for (n, _) in &meta.groups {
            intern(*n)?;
        }
        record(&mut self.bytes, 0x96, &body)?;
        for d in &self.defs {
            let s = d.section;
            let align = match s.align {
                _ if d.attributes.absolute.is_some() => 0,
                1 => 1,
                2 => 2,
                16 => 3,
                256 => 4,
                4 => 5,
                other => {
                    return Err(error(format!(
                        "OMF cannot encode {other}-byte segment alignment"
                    )));
                }
            };
            let wide = d.attributes.wide;
            let limit = if wide { 1u64 << 32 } else { 1u64 << 16 };
            if s.size > limit {
                return Err(error(format!(
                    "OMF segment `{}` exceeds its address space",
                    asm.interner.get(s.name)
                )));
            }
            // TIS OMF 1.1, pp. 37–39. B extends a zero length to the
            // entire address space for both SEGDEF and SEGDEF32.
            let big = s.size == limit;
            body.clear();
            body.push(align << 5 | d.attributes.combine << 2 | u8::from(big) << 1 | u8::from(wide));
            if let Some(frame) = d.attributes.absolute {
                body.extend_from_slice(&frame.to_le_bytes());
                body.push(0); // ABSOLUTE specifies a paragraph, no byte offset.
            }
            number(&mut body, s.size as u32, wide);
            index(&mut body, names[&s.name]);
            index(&mut body, d.attributes.class.map_or(1, |c| names[&c]));
            index(&mut body, d.attributes.overlay.map_or(1, |o| names[&o]));
            record(&mut self.bytes, 0x98 + u8::from(wide), &body)?;
        }
        for (i, (n, members)) in meta.groups.iter().enumerate() {
            let group = next(i)?;
            if self
                .selectors
                .insert(
                    *n,
                    Target {
                        method: 1,
                        id: group,
                    },
                )
                .is_some()
            {
                return Err(error("duplicate OMF segment or group"));
            }
            body.clear();
            index(&mut body, names[n]);
            for &name in members {
                let target = self.selector(name)?;
                if target.method != 0 {
                    return Err(error("an OMF group cannot contain another group"));
                }
                let d = &mut self.defs[target.id as usize - 1];
                if d.group != 0 {
                    return Err(error("an OMF segment can occur in only one group"));
                }
                d.group = group;
                body.push(0xff);
                index(&mut body, target.id);
            }
            record(&mut self.bytes, 0x9a, &body)?;
        }
        for r in &asm.relocs {
            let i = self.segment(r.section)?;
            self.defs[i as usize - 1].relocs.push(r);
        }
        Ok(())
    }

    fn symbols(&mut self) -> Result<()> {
        let asm = self.asm;
        let mut body = Vec::new();
        for (id, s) in asm.symbols.iter() {
            let name = asm.interner.get(s.name);
            if asm.nasm.omf.selectors.contains(&s.name) {
                if s.is_defined() || s.binding != Binding::Local {
                    return Err(error(format!(
                        "symbol `{name}` conflicts with an OMF segment or group"
                    )));
                }
                continue;
            }
            if s.binding == Binding::Weak || s.visibility != Visibility::Default {
                return Err(error(format!("unsupported OMF binding for `{name}`")));
            }
            body.clear();
            match s.value {
                SymbolValue::Undefined | SymbolValue::Common { .. } => {
                    if !s.used && !s.is_defined() {
                        continue;
                    }
                    let external = next(self.externals.len())?;
                    self.externals.insert(id, external);
                    string(&mut body, name)?;
                    body.push(0); // no type index
                    if let SymbolValue::Common { size, align } = s.value {
                        if align > 1 {
                            return Err(error("OMF COMDEF has no alignment field"));
                        }
                        let near =
                            asm.nasm.omf.near.contains(&id) || asm.options.dialect != Dialect::Nasm;
                        body.push(if near { 0x62 } else { 0x61 });
                        communal(&mut body, size)?;
                        if !near {
                            body.push(1);
                        }
                        record(&mut self.bytes, 0xb0, &body)?;
                    } else {
                        record(&mut self.bytes, 0x8c, &body)?;
                    }
                }
                _ if s.binding == Binding::Global => {
                    let (value, wide) = if let Some((sec, offset)) = asm.symbol_target_section(id) {
                        let seg = self.segment(sec)?;
                        let d = &self.defs[seg as usize - 1];
                        index(&mut body, d.group);
                        index(&mut body, seg);
                        (
                            u32::try_from(offset)
                                .map_err(|_| error("OMF public offset exceeds 32 bits"))?,
                            d.attributes.wide || offset > 65535,
                        )
                    } else {
                        // Absolute PUBDEF. Both indices zero introduce a frame.
                        body.extend_from_slice(&[0; 4]);
                        let v = asm
                            .symbol_number(id)
                            .filter(|v| (-0x8000_0000..=0xffff_ffff).contains(v))
                            .ok_or_else(|| error(format!("unrepresentable OMF public `{name}`")))?
                            as u32;
                        (v, v > 65535)
                    };
                    string(&mut body, name)?;
                    number(&mut body, value, wide);
                    body.push(0);
                    record(&mut self.bytes, 0x90 + u8::from(wide), &body)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn fixup(&self, r: &Relocation, pos: u16, field: &mut [u8], out: &mut Vec<u8>) -> Result<()> {
        let sym = r.symbol.ok_or_else(|| error("missing OMF fixup symbol"))?;
        let asm = self.asm;
        let name = asm.symbols.get(sym).name;
        let selector = r.kind == 1;
        let mut frame = None;
        let mut value = r.addend;
        let target = if asm.nasm.omf.selectors.contains(&name) {
            self.selector(name)?
        } else if let Some((sec, offset)) = asm.symbol_target_section(sym) {
            let id = self.segment(sec)?;
            let group = self.defs[id as usize - 1].group;
            if group != 0 {
                frame = Some(Target {
                    method: 1,
                    id: group,
                });
            }
            if !selector {
                value = value
                    .checked_add(offset as i64)
                    .ok_or_else(|| error("OMF offset overflow"))?;
            }
            Target { method: 0, id }
        } else {
            if let Some(n) = asm.nasm.omf.frames.get(&sym) {
                frame = Some(self.selector(*n)?);
            }
            let id = *self
                .externals
                .get(&sym)
                .ok_or_else(|| error("missing OMF external"))?;
            Target { method: 2, id }
        };
        if let Some(f) = r.desc.subtrahend {
            frame = Some(self.selector(asm.symbols.get(f).name)?);
        }
        // SEG label selects its preferred frame (the group when grouped).
        // A direct reference to the segment name always selects the segment.
        let target = if selector {
            frame.take().unwrap_or(target)
        } else {
            target
        };
        // The frame of an absolute SEGDEF is already known. A selector
        // fixup here would let the DOS loader add the image base again.
        if selector
            && target.method == 0
            && let Some(base) = self.defs[target.id as usize - 1].attributes.absolute
        {
            let value = value
                .checked_add(i64::from(base))
                .and_then(|v| u16::try_from(v).ok())
                .ok_or_else(|| error("OMF absolute selector exceeds 16 bits"))?;
            field.copy_from_slice(&value.to_le_bytes());
            return Ok(());
        }
        let loc = match (field.len(), selector) {
            (1, false) => 0,
            (2, false) => 1,
            (2, true) => 2,
            (4, false) => 9,
            _ => return Err(error("invalid OMF fixup width")),
        };
        // Self-relative fixups already measure from the end of the field.
        value = value
            .checked_sub(i64::from(r.desc.trailing))
            .ok_or_else(|| error("OMF addend overflow"))?;
        let bits = field.len() * 8;
        if !(-(1i64 << (bits - 1))..(1i64 << bits)).contains(&value) {
            return Err(error(format!(
                "OMF addend {value} exceeds a {bits}-bit field"
            )));
        }
        field.copy_from_slice(&value.to_le_bytes()[..field.len()]);
        let locat = 0x8000 | (u16::from(!r.desc.pcrel) << 14) | (loc << 10) | pos;
        out.extend_from_slice(&locat.to_be_bytes());
        // P=1 omits a displacement. All addends are already in LEDATA.
        out.push(frame.map_or(0x50, |f| f.method << 4) | 4 | target.method);
        if let Some(f) = frame {
            index(out, f.id);
        }
        index(out, target.id);
        Ok(())
    }

    // Keep a complete field with its data and keep FIXUPP adjacent to
    // LEDATA. A long run of references may fill FIXUPP before LEDATA.
    fn data(&mut self) -> Result<()> {
        let mut data = Vec::new();
        let mut body = Vec::new();
        let mut fixes = Vec::new();
        for i in 0..self.defs.len() {
            let d = &mut self.defs[i];
            d.relocs.sort_unstable_by_key(|r| r.offset);
            let d = &self.defs[i];
            let wide = d.attributes.wide;
            let mut relocs = d.relocs.as_slice();
            let mut frags = d.section.frags.iter().peekable();
            while let Some(first) = frags.peek() {
                if d.section.kind == SectionKind::Nobits {
                    break;
                }
                if matches!(
                    first.kind,
                    FragKind::Space { .. } | FragKind::Reserve { .. }
                ) {
                    frags.next();
                    continue;
                }
                let mut at = first.offset;
                data.clear();
                while let Some(f) = frags.next_if(|f| {
                    !matches!(f.kind, FragKind::Space { .. } | FragKind::Reserve { .. })
                }) {
                    Assembler::append_fragment(f, &mut data);
                }
                let mut remaining = data.as_slice();
                while !remaining.is_empty() {
                    body.clear();
                    fixes.clear();
                    index(&mut body, i as u16 + 1);
                    number(&mut body, at as u32, wide);
                    let start = body.len();
                    let mut n = remaining.len().min(MAX_BODY - start);
                    let mut end = 0;
                    let mut wide_fix = wide;
                    for &r in relocs.iter() {
                        if r.offset < at + end as u64 {
                            return Err(error("overlapping or misplaced OMF fixup"));
                        }
                        if r.offset >= at + n as u64 {
                            break;
                        }
                        let pos = (r.offset - at) as usize;
                        let size = usize::from(r.desc.size);
                        if pos + size > n || fixes.len() + 7 > MAX_BODY {
                            if pos == 0 {
                                return Err(error("OMF fixup crosses uninitialized storage"));
                            }
                            n = pos;
                            break;
                        }
                        body.extend_from_slice(&remaining[end..pos + size]);
                        end = pos + size;
                        self.fixup(r, pos as u16, &mut body[start + pos..], &mut fixes)?;
                        wide_fix |= size == 4;
                        relocs = &relocs[1..];
                    }
                    body.extend_from_slice(&remaining[end..n]);
                    record(&mut self.bytes, 0xa0 + u8::from(wide), &body)?;
                    if !fixes.is_empty() {
                        record(&mut self.bytes, 0x9c + u8::from(wide_fix), &fixes)?;
                    }
                    remaining = &remaining[n..];
                    at += n as u64;
                }
            }
            if !relocs.is_empty() {
                return Err(error("OMF fixup outside initialized data"));
            }
        }
        Ok(())
    }

    /// TIS OMF 1.1, pp. 33–34. A THEADR identifies the source file for
    /// subsequent LINNUM groups. Each group references a single segment.
    fn lines(&mut self) -> Result<()> {
        let asm = self.asm;
        let mut current = asm
            .dwarf
            .line
            .source
            .main
            .and_then(|id| asm.sm.file(id).name.to_str());
        let mut body = Vec::new();
        for (section, rows) in &asm.dwarf.line.sequences {
            if rows.is_empty() {
                continue;
            }
            let seg = self.segment(*section)?;
            let d = &self.defs[usize::from(seg) - 1];
            let wide = d.attributes.wide;
            let kind = if wide { 0x95 } else { 0x94 };
            let stride = if wide { 6 } else { 4 };
            for row in rows {
                let off = asm.row_addr(row);
                // A deferred TIMES count may have become zero during layout.
                if off >= d.section.size
                    || d.section
                        .frags
                        .get(row.pos.1 as usize)
                        .is_some_and(|f| f.size() == 0)
                {
                    continue;
                }
                let path = row
                    .gen_path
                    .as_deref()
                    .ok_or_else(|| error("missing OMF line source"))?;
                let line = row.loc.line;
                if !(1..=0x7fff).contains(&line) {
                    return Err(error(format!(
                        "OMF line number exceeds 32767 at {path}:{line}"
                    )));
                }
                if !body.is_empty() && (body.len() + stride > MAX_BODY || current != Some(path)) {
                    record(&mut self.bytes, kind, &body)?;
                    body.clear();
                }
                if current != Some(path) {
                    string(&mut body, path)?;
                    record(&mut self.bytes, 0x80, &body)?;
                    body.clear();
                    current = Some(path);
                }
                if body.is_empty() {
                    index(&mut body, d.group);
                    index(&mut body, seg);
                }
                number(&mut body, line, false);
                number(&mut body, off as u32, wide);
            }
            if !body.is_empty() {
                record(&mut self.bytes, kind, &body)?;
                body.clear();
            }
        }
        Ok(())
    }

    fn end(&mut self) -> Result<()> {
        let asm = self.asm;
        let Some(sym) = asm
            .interner
            .lookup("..start")
            .and_then(|n| asm.symbols.lookup(n))
        else {
            return record(&mut self.bytes, 0x8a, &[0]);
        };
        let (sec, off) = asm
            .symbol_target_section(sym)
            .ok_or_else(|| error("OMF ..start must be a label"))?;
        let id = self.segment(sec)?;
        let d = &self.defs[id as usize - 1];
        let wide = d.attributes.wide;
        if off >= d.section.size {
            return Err(error("OMF entry point outside its segment"));
        }
        // MODEND with Main, Start and X bits set and a logical address.
        let mut body = vec![0xc1, 0x50];
        index(&mut body, id);
        number(&mut body, off as u32, wide);
        record(&mut self.bytes, 0x8a + u8::from(wide), &body)
    }
}

/// Write an OMF relocatable module after layout with [Format::Omf].
pub fn build(asm: &Assembler) -> Result<Vec<u8>> {
    if !asm.options.relocatable || asm.options.format != Format::Omf || !supports(asm.target()) {
        return Err(error(
            "OMF requires relocatable i8086 or i386 layout with Format::Omf",
        ));
    }
    let mut module = Module {
        asm,
        defs: Vec::new(),
        segments: vec![0; asm.sections.len()],
        selectors: HashMap::new(),
        externals: HashMap::new(),
        bytes: Vec::new(),
    };
    let name = asm
        .sm
        .files()
        .iter()
        .find(|f| !f.name.to_string_lossy().starts_with('<'))
        .and_then(|f| f.name.file_name()?.to_str())
        .unwrap_or("rsasm");
    let mut header = Vec::new();
    string(&mut header, name)?;
    record(&mut module.bytes, 0x80, &header)?;
    if asm.options.debug_source {
        // COMENT class A1, Microsoft debugger style, version 1.
        record(&mut module.bytes, 0x88, &[0, 0xa1, 1, b'C', b'V'])?;
    }
    module.dlls()?;
    module.definitions()?;
    module.symbols()?;
    module.data()?;
    if asm.options.debug_source {
        module.lines()?;
    }
    module.end()?;
    Ok(module.bytes)
}
