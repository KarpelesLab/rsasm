//! MACRO-11 §§6.5.4 and 6.7. Each program section has a separate
//! location counter. Attributes that only affect a DEC linker are
//! retained to check later declarations of the same section.
use super::*;
use crate::section::{FragKind, Fragment, SectionFlags, SectionId, SectionKind, Variant};

const READ_ONLY: u8 = 1;
const DATA: u8 = 2;
const GLOBAL: u8 = 4;
const ABSOLUTE: u8 = 8;
const OVERLAY: u8 = 16;
const SAVE: u8 = 32;

#[derive(Default)]
pub(super) struct Sections {
    attrs: HashMap<SectionId, u8>,
    saved: Vec<(SectionId, u32, Option<u64>)>,
    limits: Vec<(SectionId, u32)>,
    words: Vec<(SectionId, u32, Span)>,
}

impl Assembler {
    pub(super) fn macro11_section(&mut self, stmt: &Statement, op: &str) {
        let mut cur = stmt.arg_cursor();
        let span = stmt.span;
        if op == ".save" {
            self.expect_end(&mut cur);
            if self.macro11.sections.saved.len() == 16 {
                self.diags
                    .error(span, "MACRO-11 allows 16 nested .SAVE directives");
                return;
            }
            let s = self.cur_section();
            s.seal();
            let mark = (s.id, s.next_frag_index(), s.origin);
            self.macro11.sections.saved.push(mark);
            return;
        }
        if !self.macro11.lsb {
            self.macro11.new_block();
        }
        if op == ".restore" {
            self.expect_end(&mut cur);
            let Some((id, end, origin)) = self.macro11.sections.saved.pop() else {
                self.diags.error(span, ".RESTORE without .SAVE");
                return;
            };
            self.set_section(id);
            let s = self.cur_section();
            if end != s.next_frag_index() || origin != s.origin {
                self.diags
                    .error(span, ".RESTORE would overwrite a modified section");
            }
            return;
        }

        let unnamed = cur.at_end() || cur.check_punct(Punct::Comma);
        let (name, mut attrs) = if op == ".asect" {
            self.expect_end(&mut cur);
            (self.interner.intern(".ABS."), GLOBAL | ABSOLUTE | OVERLAY)
        } else if unnamed {
            (self.section(SectionId(0)).name, 0)
        } else {
            let Some((n, _)) = self.expect_name(&mut cur) else {
                return;
            };
            (n, if op == ".csect" { GLOBAL | OVERLAY } else { 0 })
        };
        let mut specified = 0;
        while !cur.at_end() {
            cur.eat_punct(Punct::Comma);
            let Some((n, at)) = self.expect_name(&mut cur) else {
                return;
            };
            let attr = self.interner.get(n);
            let (bit, set) = match attr {
                "RO" | "RW" => (READ_ONLY, attr == "RO"),
                "I" | "D" => (DATA, attr == "D"),
                "GBL" | "LCL" => (GLOBAL, attr == "GBL"),
                "ABS" | "REL" => (ABSOLUTE, attr == "ABS"),
                "OVR" | "CON" => (OVERLAY, attr == "OVR"),
                "SAV" | "NOSAV" => (SAVE, attr == "SAV"),
                _ => {
                    self.diags
                        .error(at, format!("unknown .PSECT attribute {attr}"));
                    return;
                }
            };
            if specified & bit != 0 && (attrs & bit != 0) != set {
                self.diags
                    .error(at, format!("conflicting .PSECT attribute {attr}"));
                return;
            }
            specified |= bit;
            if set {
                attrs |= bit;
            } else {
                attrs &= !bit;
            }
        }
        let mut flags = SectionFlags::text();
        flags.write = attrs & READ_ONLY == 0;
        flags.exec = attrs & DATA == 0;
        let align = if flags.exec { 2 } else { 1 };
        let id = self.get_or_create_section(name, SectionKind::Progbits, flags, align);
        if let Some(&old) = self.macro11.sections.attrs.get(&id) {
            if (old ^ attrs) & specified != 0 {
                self.diags
                    .error(span, ".PSECT attributes differ from the first declaration");
            }
        } else {
            self.macro11.sections.attrs.insert(id, attrs);
            let s = self.section_mut(id);
            s.flags = flags;
            s.align = s.align.max(align);
        }
        self.set_section(id);
    }

    pub(super) fn macro11_limit(&mut self, stmt: &Statement) {
        self.expect_end(&mut stmt.arg_cursor());
        if self.options.relocatable {
            self.diags
                .error(stmt.span, ".LIMIT requires a flat PDP-11 image");
            return;
        }
        let frag = self.cur_section().push(Fragment::new(
            FragKind::Bytes {
                variants: vec![Variant::new(vec![0; 4])],
                chosen: 0,
            },
            stmt.span,
        ));
        self.macro11.sections.limits.push((self.cur, frag));
    }

    // §6.5 requires a diagnostic for a word at an odd address. Keep
    // the statement boundary so section origins and .EVEN have already
    // been settled when that address is checked.
    pub(super) fn macro11_mark_word(&mut self, span: Span) {
        let section = self.cur_section();
        section.seal();
        let mark = (section.id, section.next_frag_index(), span);
        self.macro11.sections.words.push(mark);
    }

    pub(crate) fn macro11_finish_sections(&mut self) {
        if self.options.relocatable {
            for range in &self.macro11.strict {
                for node in &self.exprs.nodes[range.start..range.end.min(self.exprs.len())] {
                    if let crate::expr::ExprKind::Sym(name) = node.kind
                        && !self.symbols.lookup(name).is_some_and(|id| {
                            let sym = self.symbols.get(id);
                            sym.is_defined() || sym.binding != Binding::Local
                        })
                    {
                        self.diags.error(
                            node.span,
                            format!(
                                "undefined symbol {} with .DSABL GBL",
                                self.interner.get(name)
                            ),
                        );
                    }
                }
            }
        }
        for (&id, &flags) in &self.macro11.sections.attrs {
            if flags & ABSOLUTE != 0 {
                self.sections[id.0 as usize].origin.get_or_insert(0);
            }
        }
    }

    pub(crate) fn macro11_limits(&mut self) {
        for s in &self.sections {
            if s.flags.alloc
                && s.size > 0
                && (s.size > 65536 || (!self.options.relocatable && s.addr + s.size > 65536))
            {
                let span = s.frags.last().map_or(Span::DUMMY, |f| f.span);
                self.diags
                    .error(span, "section exceeds the 16-bit PDP-11 address space");
                return;
            }
        }
        for &(id, index, span) in &self.macro11.sections.words {
            let s = self.section(id);
            let offset = s.frags.get(index as usize).map_or(s.size, |f| f.offset);
            if (s.addr + offset) & 1 != 0 {
                self.diags
                    .error(span, "PDP-11 word at an odd address, use .EVEN before it");
            }
        }
        if self.macro11.sections.limits.is_empty() {
            return;
        }
        let low = crate::output::raw::image_start(self);
        let high = self
            .sections
            .iter()
            .filter(|s| s.flags.alloc && s.size > 0)
            .map(|s| s.addr + s.size)
            .max()
            .unwrap_or(0);
        let Some(top) = high.checked_next_multiple_of(4).filter(|n| *n <= 65536) else {
            self.diags
                .error(Span::DUMMY, ".LIMIT exceeds the PDP-11 address space");
            return;
        };
        for &(section, frag) in &self.macro11.sections.limits {
            let slot = &mut self.sections[section.0 as usize].frags[frag as usize];
            if let FragKind::Bytes { variants, .. } = &mut slot.kind {
                variants[0].bytes[..2].copy_from_slice(&(low as u16).to_le_bytes());
                variants[0].bytes[2..].copy_from_slice(&(top as u16).to_le_bytes());
            }
        }
    }
}
