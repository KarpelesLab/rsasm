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
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
}

pub(crate) struct Import {
    pub symbol: SymbolId,
    pub module: Name,
    pub entry: Entry,
}

pub(crate) enum Entry {
    Name(Name),
    Ordinal(u16),
}

pub(crate) struct Export {
    pub symbol: SymbolId,
    pub public: Name,
    pub ordinal: Option<u16>,
    pub flags: u8,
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

fn ordinal(n: u64) -> Result<u16, &'static str> {
    u16::try_from(n)
        .ok()
        .filter(|v| *v != 0)
        .ok_or("OMF ordinal must be in 1..65535")
}

impl Assembler {
    fn omf_dll_name(&mut self, t: &Token) -> Result<Name, &'static str> {
        match t.kind {
            TokKind::Ident(n) => Ok(n),
            TokKind::Str(i) => {
                let name = std::str::from_utf8(self.pool.get(i))
                    .map_err(|_| "expected a UTF-8 OMF name")?;
                if name.is_empty() || name.contains('\0') {
                    return Err("invalid OMF name");
                }
                Ok(self.interner.intern(name))
            }
            _ => Err("expected a name in OMF DLL directive"),
        }
    }

    pub(crate) fn omf_dll(
        &mut self,
        args: &[Token],
        import: bool,
        span: Span,
    ) -> Result<(), &'static str> {
        let Some(internal) = args.first().and_then(Token::ident) else {
            return Err("expected an internal symbol name");
        };
        let symbol = self.symbols.intern(internal, span);
        if import {
            if !(2..=3).contains(&args.len()) {
                return Err("expected IMPORT symbol module [name or ordinal]");
            }
            let module = self.omf_dll_name(&args[1])?;
            let entry = match args.get(2) {
                Some(t) => match t.kind {
                    TokKind::Int(n) => Entry::Ordinal(ordinal(n)?),
                    _ => Entry::Name(self.omf_dll_name(t)?),
                },
                None => Entry::Name(internal),
            };
            self.nasm.omf.imports.push(Import {
                symbol,
                module,
                entry,
            });
            // Even an import-library member with no code needs EXTDEF.
            self.symbols.get_mut(symbol).used = true;
            return Ok(());
        }

        let public = match args.get(1) {
            Some(t) => self.omf_dll_name(t)?,
            None => internal,
        };
        let mut flags = 0;
        let mut ord = None;
        let mut parm = false;
        let mut attrs = args.get(2..).unwrap_or_default();
        while let Some((t, tail)) = attrs.split_first() {
            attrs = tail;
            if let TokKind::Int(n) = t.kind {
                if ord.replace(ordinal(n)?).is_some() {
                    return Err("duplicate OMF export ordinal");
                }
                continue;
            }
            let key = t.ident().map(|n| self.interner.get(n)).unwrap_or("");
            if key.eq_ignore_ascii_case("resident") && flags & 0x40 == 0 {
                flags |= 0x40;
            } else if key.eq_ignore_ascii_case("nodata") && flags & 0x20 == 0 {
                flags |= 0x20;
            } else if key.eq_ignore_ascii_case("parm") && !parm {
                if attrs.len() < 2 || !attrs[0].is_punct(Punct::Eq) {
                    return Err("expected PARM=word_count");
                }
                let TokKind::Int(n @ 0..=31) = attrs[1].kind else {
                    return Err("OMF parameter word count must be in 0..31");
                };
                flags |= n as u8;
                parm = true;
                attrs = &attrs[2..];
            } else {
                return Err("unknown or repeated OMF export attribute");
            }
        }
        self.nasm.omf.exports.push(Export {
            symbol,
            public,
            ordinal: ord,
            flags,
        });
        Ok(())
    }
}
