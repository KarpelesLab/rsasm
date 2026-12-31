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
                "class" | "align" if args.len() >= 2 && args[0].is_punct(Punct::Eq) => {
                    args = &args[1..];
                    if attr == "class" && class.is_none() {
                        class = match args[0].kind {
                            TokKind::Str(i) => Some(
                                self.interner
                                    .intern(&String::from_utf8_lossy(self.pool.get(i))),
                            ),
                            _ => args[0].ident(),
                        };
                        if class.is_none() {
                            self.diags.error(t.span, "expected an OMF class name");
                            return;
                        }
                        args = &args[1..];
                    } else if attr == "align" && align.is_none() {
                        let end = args
                            .iter()
                            .enumerate()
                            .skip(1)
                            .find(|(_, t)| t.preceded_by_space)
                            .map_or(args.len(), |(i, _)| i);
                        let mut cur = Cursor::new(&args[..end]);
                        let Some(e) = self.parse_expr(&mut cur) else {
                            return;
                        };
                        self.expect_end(&mut cur);
                        let Some(value) = self.eval_absolute(e, "OMF segment alignment") else {
                            return;
                        };
                        if !matches!(value, 1 | 2 | 4 | 16 | 256) {
                            self.diags
                                .error(t.span, "OMF alignment must be 1, 2, 4, 16 or 256");
                            return;
                        }
                        align = Some(value as u64);
                        args = &args[end..];
                    } else {
                        self.diags.error(t.span, "duplicate OMF segment attribute");
                        return;
                    }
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
