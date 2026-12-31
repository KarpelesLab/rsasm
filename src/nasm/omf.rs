//! NASM OBJ segment attributes and groups. Segment and group names refer
//! to selectors. A label in a segment denotes an offset in its default frame.
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind, Token};
use crate::section::{SectionFlags, SectionId, SectionKind};
use crate::source::Span;
use crate::symbol::SymbolId;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct State {
    pub segments: HashMap<SectionId, Segment>,
    pub groups: Vec<(Name, Vec<Name>)>,
    pub selectors: HashSet<Name>,
    pub near: HashSet<SymbolId>,
    pub frames: HashMap<SymbolId, Name>,
}

#[derive(Copy, Clone)]
pub(crate) struct Segment {
    pub class: Option<Name>,
    pub overlay: Option<Name>,
    pub absolute: Option<u16>,
    pub combine: u8,
    pub wide: bool,
}

impl Assembler {
    pub(crate) fn omf_group(&mut self, args: &[Token], span: Span) {
        let Some(group) = args.first().and_then(Token::ident) else {
            self.diags.error(span, "expected an OMF group name");
            return;
        };
        let mut members = Vec::new();
        for t in &args[1..] {
            let Some(member) = t.ident() else {
                self.diags.error(t.span, "expected a segment name");
                return;
            };
            members.push(member);
        }
        if members.is_empty() {
            self.diags
                .error(span, "an OMF group needs at least one segment");
            return;
        }
        if !self.nasm.omf.selectors.insert(group) {
            self.diags
                .error(span, "OMF group or segment already declared");
            return;
        }
        self.nasm.omf.groups.push((group, members));
    }

    pub(crate) fn omf_segment(&mut self, name: String, mut args: &[Token], span: Span) {
        let name = self.interner.intern(&name);
        let mut combine = None;
        let mut wide = None;
        let mut align = None;
        let mut class = None;
        let mut overlay = None;
        let mut absolute = None;
        while let Some((t, tail)) = args.split_first() {
            args = tail;
            let Some(n) = t.ident() else {
                self.diags
                    .error(t.span, "expected an OMF segment attribute");
                return;
            };
            let attr = self.interner.get(n).to_ascii_lowercase();
            match attr.as_str() {
                "use16" | "use32" if wide.is_none() => wide = Some(attr == "use32"),
                "private" | "public" | "stack" | "common" if combine.is_none() => {
                    combine = Some(match attr.as_str() {
                        "private" => 0,
                        "public" => 2,
                        "stack" => 5,
                        _ => 6,
                    });
                }
                "class" | "overlay" if args.len() >= 2 && args[0].is_punct(Punct::Eq) => {
                    let slot = if attr == "class" {
                        &mut class
                    } else {
                        &mut overlay
                    };
                    if slot.is_some() {
                        self.diags.error(t.span, format!("duplicate OMF {attr}"));
                        return;
                    }
                    *slot = match args[1].kind {
                        TokKind::Str(i) => Some(
                            self.interner
                                .intern(&String::from_utf8_lossy(self.pool.get(i))),
                        ),
                        _ => args[1].ident(),
                    };
                    if slot.is_none() {
                        self.diags
                            .error(t.span, format!("expected an OMF {attr} name"));
                        return;
                    }
                    args = &args[2..];
                }
                "align" | "absolute" if args.len() >= 2 && args[0].is_punct(Punct::Eq) => {
                    if align.is_some() || absolute.is_some() {
                        self.diags
                            .error(t.span, "only one of OMF ALIGN and ABSOLUTE is permitted");
                        return;
                    }
                    let mut cur = Cursor::new(&args[1..]);
                    let Some(e) = self.parse_expr(&mut cur) else {
                        return;
                    };
                    let Some(value) = self.eval_absolute(e, "OMF segment attribute") else {
                        return;
                    };
                    if attr == "absolute" {
                        let Ok(frame) = u16::try_from(value) else {
                            self.diags
                                .error(t.span, "OMF absolute frame must be in 0..65535");
                            return;
                        };
                        absolute = Some(frame);
                    } else if matches!(value, 1 | 2 | 4 | 16 | 256) {
                        align = Some(value as u64);
                    } else {
                        self.diags
                            .error(t.span, "OMF alignment must be 1, 2, 4, 16 or 256");
                        return;
                    }
                    args = cur.rest();
                }
                _ => {
                    self.diags.error(
                        t.span,
                        format!("unknown or conflicting OMF segment attribute `{attr}`"),
                    );
                    return;
                }
            }
        }
        let id = self.get_or_create_section(name, SectionKind::Progbits, SectionFlags::data(), 1);
        let omf = &mut self.nasm.omf;
        let segment = if let Some(&seg) = omf.segments.get(&id) {
            if class.is_some() && class != seg.class
                || overlay.is_some() && overlay != seg.overlay
                || absolute.is_some() && absolute != seg.absolute
                || align.is_some() && seg.absolute.is_some()
                || combine.is_some_and(|c| c != seg.combine)
                || wide.is_some_and(|w| w != seg.wide)
            {
                self.diags.error(
                    span,
                    "conflicting attributes for previously declared OMF segment",
                );
                return;
            }
            seg
        } else {
            if !omf.selectors.insert(name) {
                self.diags
                    .error(span, "OMF segment conflicts with a group name");
                return;
            }
            let seg = Segment {
                class,
                overlay,
                absolute,
                combine: combine.unwrap_or(2),
                wide: wide.unwrap_or(self.arch.name() == "i386"),
            };
            omf.segments.insert(id, seg);
            seg
        };
        let sec = self.section_mut(id);
        sec.explicit = true;
        sec.align = sec.align.max(align.unwrap_or(1));
        self.set_section(id);
        self.nasm.absolute = None;
        self.arch_state.bits = if segment.wide { 32 } else { 16 };
    }
}
