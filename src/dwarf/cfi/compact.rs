//! GNU MIPS compact exception tables. Each eight-byte .eh_frame_entry
//! holds a PC-relative function address and either three inline opcodes,
//! a reference to a .gnu_extab program, or a reference to a normal FDE.
//! Low bits on the pointers distinguish the three forms.

use super::{
    Assembler, Blob, Cursor, Fde, Flavor, Pos, Punct, RelocClass, SectionFlags, SectionId, Span,
};
use crate::dwarf::{CfiTarget, DwarfTarget};
use crate::section::{FixupKind, FragKind, Fragment};

const END: u8 = 0x5c;
const NOP: u8 = 0x5f;

#[derive(Clone, Debug, Default)]
pub(super) struct Frame {
    personality: Option<u8>,
    /// An empty list of compact operations is itself a valid program.
    opcodes: Option<Vec<u8>>,
    /// Already written to .gnu_extab to be followed by an inline LSDA.
    pub(super) inline: Option<Pos>,
}

impl Frame {
    fn needs_fde(&self, fde: &Fde) -> bool {
        self.opcodes.is_none() || (fde.lsda.is_some() && self.inline.is_none())
    }
}

impl Assembler {
    /// GNU as leaves the addend in PC-relative fields of these tables
    /// even in a MIPS64 RELA object. Keep ordinary MIPS assembly on the
    /// LLVM convention chosen by the backend.
    pub(crate) fn compact_frame_addend(&self, kind: &FixupKind) -> bool {
        self.dwarf.cfi.compact && kind.pcrel && kind.class == RelocClass::FrameSymbol
    }

    pub(super) fn compact_directive(
        &mut self,
        name: &str,
        cur: &mut Cursor<'_>,
        span: Span,
    ) -> Option<()> {
        if !self.dwarf.cfi.compact {
            self.diags.error(
                span,
                format!("`{name}` requires MIPS `.cfi_sections .eh_frame_entry`"),
            );
            return None;
        }
        if name == ".cfi_inline_lsda" {
            return self.inline_lsda(cur, span);
        }
        let Some(i) = self.open_frame() else {
            self.diags
                .error(span, "compact unwind directive outside .cfi_startproc");
            return None;
        };
        if name == ".cfi_personality_id" {
            let id = self.cfi_const(cur)?;
            if !(1..=3).contains(&id) {
                self.diags
                    .error(span, "MIPS compact personality id must be 1, 2 or 3");
                return None;
            }
            self.dwarf.cfi.fdes[i].compact.as_mut()?.personality = Some(id as u8);
        } else {
            let mut opcodes = Vec::new();
            if !cur.at_end() {
                loop {
                    let byte = self.cfi_const(cur)?;
                    if !(-128..=255).contains(&byte) {
                        self.diags
                            .error(span, "compact unwind opcode does not fit in a byte");
                        return None;
                    }
                    opcodes.push(byte as u8);
                    if cur.eat_punct(Punct::Comma).is_none() {
                        break;
                    }
                }
            }
            self.dwarf.cfi.fdes[i].compact.as_mut()?.opcodes = Some(opcodes);
        }
        Some(())
    }

    fn inline_lsda(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        let power = if cur.at_end() {
            1
        } else {
            self.cfi_const(cur)?
        };
        if !(0..=31).contains(&power) {
            self.diags
                .error(span, "compact LSDA alignment exponent out of range");
            return None;
        }
        let Some(index) = self
            .current_frame()
            .filter(|&i| self.dwarf.cfi.fdes[i].end.is_some())
        else {
            self.diags
                .error(span, "`.cfi_inline_lsda` requires a completed frame");
            return None;
        };
        let fde = &self.dwarf.cfi.fdes[index];
        if fde.lsda.is_none() {
            self.diags
                .error(span, "`.cfi_inline_lsda` requires a preceding `.cfi_lsda`");
            return None;
        }
        if fde.compact.as_ref()?.inline.is_some() {
            self.diags
                .error(span, "duplicate `.cfi_inline_lsda` for the same frame");
            return None;
        }
        let fde = fde.clone();
        let ptr = self.target().pointer_bytes(&self.target().initial_state());
        let pos = self.extab_program(&fde, 1 << power.max(1), ptr)?;
        self.dwarf.cfi.fdes[index].compact.as_mut()?.inline = Some(pos);
        self.set_section(pos.0);
        Some(())
    }

    /// GNU as derives a suffix from the input section. In particular
    /// .text.foo gets .eh_frame_entry.foo and .gnu_extab.foo.
    fn compact_section(&mut self, code: SectionId, entry: bool, align: u64) -> SectionId {
        let text = self.interner.get(self.section(code).name);
        let suffix = text.trim_start_matches('.').split_once('.').map(|(_, s)| s);
        let name = match (entry, suffix) {
            (true, Some(s)) => format!(".eh_frame_entry.{s}"),
            (true, None) if text != ".text" => format!(".eh_frame_entry.{text}"),
            (true, None) => ".eh_frame_entry".into(),
            (false, Some(s)) => format!(".gnu_extab.{s}"),
            (false, None) => ".gnu_extab".into(),
        };
        let flags = SectionFlags {
            alloc: true,
            ..SectionFlags::default()
        };
        self.dwarf_section(&name, flags, 0, align)
    }

    fn extab_program(&mut self, fde: &Fde, align: u64, ptr: u8) -> Option<Pos> {
        let frame = fde.compact.as_ref()?;
        let sec = self.compact_section(fde.start.0, false, align);
        self.section_mut(sec).push(Fragment::new(
            FragKind::Align {
                align,
                fill: vec![0],
                max_skip: None,
                pad: 0,
                nop_state: None,
            },
            fde.span,
        ));
        let start = self.next_pos(sec);
        let Some(ops) = &frame.opcodes else {
            // The fallback FDE still points at the LSDA following here.
            return Some(start);
        };
        let mut b = Blob::new(self.target().endian());
        if let Some((enc, e)) = fde.personality.filter(|_| frame.personality.is_none()) {
            b.u8(0);
            self.encoded_pointer(&mut b, enc, e, ptr, RelocClass::Plain);
        } else {
            b.u8(frame.personality.unwrap_or(1));
        }
        b.bytes.extend_from_slice(ops);
        // Pad *before* END so that the first LSDA byte after it is aligned.
        let size = (b.len() + 1).next_multiple_of(align) - b.len() - 1;
        self.push_blob(sec, b, fde.span);
        if size != 0 {
            self.section_mut(sec).push(Fragment::new(
                FragKind::Fill {
                    pattern: vec![NOP],
                    size,
                },
                fde.span,
            ));
        }
        let mut end = Blob::new(self.target().endian());
        end.u8(END);
        self.push_blob(sec, end, fde.span);
        Some(start)
    }

    pub(super) fn emit_mips_compact(&mut self, target: &DwarfTarget, cfi: &CfiTarget, ptr: u8) {
        // The compact format is GNU-specific. Its fallback FDEs always use
        // four-byte PC-relative addresses and a data alignment factor of -4,
        // including in 64-bit objects.
        let mut target = target.clone();
        target.flavor = Flavor::Gnu;
        let mut cfi = cfi.clone();
        cfi.data_align = -4;
        cfi.fde_encoding = 0x1b;
        let fdes = std::mem::take(&mut self.dwarf.cfi.fdes);
        let fallback: Vec<_> = fdes
            .iter()
            .filter(|f| f.compact.as_ref().is_some_and(|c| c.needs_fde(f)))
            .collect();
        let mut offsets = self
            .gnu_frames(&target, &cfi, true, ptr, fallback.into_iter())
            .into_iter();
        for fde in &fdes {
            let Some(frame) = &fde.compact else {
                continue;
            };
            let mut b = Blob::new(self.target().endian());
            let short = fde.personality.is_none()
                && fde.lsda.is_none()
                && frame.opcodes.as_ref().is_some_and(|ops| ops.len() <= 3);
            let start = self.pos_expr(fde.start, u64::from(!short));
            b.fixup(
                4,
                start,
                self.pcrel_kind(4).with_class(RelocClass::FrameSymbol),
            );
            if short {
                b.u8(1);
                b.bytes
                    .extend_from_slice(frame.opcodes.as_deref().unwrap_or_default());
                b.bytes.resize(8, END);
            } else {
                let destination = if frame.needs_fde(fde) {
                    offsets.next().map(|(base, offset)| (base, offset + 1))
                } else {
                    frame
                        .inline
                        .or_else(|| self.extab_program(fde, 2, ptr))
                        .map(|pos| (pos, 0))
                };
                let Some((pos, addend)) = destination else {
                    self.diags
                        .error(fde.span, "missing compact unwind destination");
                    continue;
                };
                let expr = self.pos_expr(pos, addend);
                b.fixup(
                    4,
                    expr,
                    self.pcrel_kind(4).with_class(RelocClass::FrameSymbol),
                );
            }
            let sec = self.compact_section(fde.start.0, true, 4);
            self.push_blob(sec, b, fde.span);
        }
        if let Some(start) = self.dwarf.cfi.gnu_debug_from {
            self.gnu_frames(&target, &cfi, false, ptr, fdes[start..].iter());
        }
        self.dwarf.cfi.fdes = fdes;
    }
}
