//! Renesas section operators. An ELF object cannot predict the size or
//! start of the *output* section, which may include several input files.
//! Use linker-script symbols there. In a flat image the assembler has the
//! entire section, so its first and last fragment boundaries suffice.

use super::*;
use crate::expr::{BinOp, ExprKind};
use crate::intern::Name;
use crate::lexer::Token;
use crate::symbol::SymbolValue;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    Start,
    Size,
    Stop,
}

impl Bound {
    fn symbol(self) -> &'static str {
        match self {
            Self::Start => "__start_",
            Self::Size => "__size_",
            Self::Stop => "__stop_",
        }
    }
}

pub(crate) struct SectionRef {
    bound: Bound,
    section: Name,
    symbol: Name,
    span: Span,
}

impl Assembler {
    /// Read a section name directly, so a label of the same name or an
    /// expression symbol does not change which section the operator means.
    fn section_term(&self, tokens: &[Token]) -> Option<(Bound, Name, usize)> {
        let [op, head, rest @ ..] = tokens else {
            return None;
        };
        let rx = self.options.dialect == Dialect::CcRx;
        let word = self.interner.get(op.ident()?);
        let bound = if word.eq_ignore_ascii_case("SIZEOF") {
            Bound::Size
        } else if word.eq_ignore_ascii_case(if rx { "TOPOF" } else { "STARTOF" }) {
            Bound::Start
        } else {
            return None;
        };
        if rx && !head.preceded_by_space {
            return None;
        }
        if head.is_punct(Punct::LParen)
            && let [name, close, ..] = rest
            && close.is_punct(Punct::RParen)
        {
            return Some((bound, name.ident()?, 4));
        }
        if rx {
            Some((bound, head.ident()?, 2))
        } else {
            None
        }
    }

    /// Process after macro substitution. Leave the surrounding expression
    /// intact, including nested CC-RL LOW(HIGHW(STARTOF(...))) selectors.
    pub(crate) fn cc_section_terms(&mut self, stmt: &mut Statement) {
        let dialect = self.options.dialect;
        let directive = match stmt.body {
            Some(Body::Directive { name, .. }) => self.interner.get(name),
            _ => "",
        };
        if matches!(directive, ".define" | ".include" | "$include" | "$binclude") {
            return;
        }
        let dw = directive.eq_ignore_ascii_case(".dw");
        let mut at = stmt.args;
        let toks = &mut stmt.toks;
        let mut seen = false;
        while at < toks.len() {
            let Some((mut op, section, mut width)) = self.section_term(&toks[at..]) else {
                at += 1;
                continue;
            };
            if dialect == Dialect::CcRh && !dw {
                self.diags
                    .error(toks[at].span, "CC-RH section operators require `.dw`");
                return;
            }
            // The manuals allow STARTOF(s) + SIZEOF(s) as a single
            // reference to the address just past this output section.
            if toks
                .get(at + width)
                .is_some_and(|t| t.is_punct(Punct::Plus))
                && let Some((rhs, other, n)) = self.section_term(&toks[at + width + 1..])
                && section == other
                && op != rhs
            {
                op = Bound::Stop;
                width += n + 1;
            }
            let span = toks[at].span.to(toks[at + width - 1].span);
            if dialect.is_cc() {
                // CC-RL pp. 471-472, CC-RH pp. 418-419.
                let in_expr = |t: &Token| {
                    !matches!(
                        t.kind,
                        TokKind::Punct(
                            Punct::LParen
                                | Punct::RParen
                                | Punct::Comma
                                | Punct::Hash
                                | Punct::Bang
                        )
                    )
                };
                if seen
                    || (at > stmt.args && in_expr(&toks[at - 1]))
                    || toks.get(at + width).is_some_and(in_expr)
                {
                    self.diags.error(
                        span,
                        "only STARTOF(section) + SIZEOF(section) may combine section operators",
                    );
                    return;
                }
                seen = true;
            }
            let prefix = if self.options.relocatable { "" } else { ".L\0" };
            let symbol = self.interner.intern(&format!(
                "{prefix}{}{}",
                op.symbol(),
                self.interner.get(section)
            ));
            if !self.options.relocatable {
                self.cc_section_refs.push(SectionRef {
                    bound: op,
                    section,
                    symbol,
                    span,
                });
            }
            let mut token = toks[at];
            token.span = span;
            token.kind = TokKind::Ident(symbol);
            // CC-RH data normally treats a bare label as an offset. The
            // generated symbol already denotes the requested value.
            if dialect == Dialect::CcRh {
                toks[at].kind = TokKind::Punct(Punct::Hash);
                toks[at + 1] = token;
                toks.drain(at + 2..at + width);
                at += 2;
            } else {
                toks[at] = token;
                toks.drain(at + 1..at + width);
                at += 1;
            }
        }
    }

    /// Capture boundaries after tail padding has been appended. Their
    /// addresses continue to track instruction relaxation and alignment.
    pub(crate) fn bind_cc_section_refs(&mut self) {
        for SectionRef {
            bound,
            section,
            symbol,
            span,
        } in std::mem::take(&mut self.cc_section_refs)
        {
            let Some(sec) = self.sections.iter().find(|s| s.name == section) else {
                let name = self.interner.get(section);
                self.diags
                    .error(span, format!("unknown section `{name}` in flat output"));
                continue;
            };
            let section = sec.id;
            let end = sec.frags.len() as u32;
            let id = self.symbols.intern(symbol, span);
            if self.symbols.get(id).is_defined() {
                continue;
            }
            let value = match bound {
                Bound::Start => SymbolValue::Label { section, frag: 0 },
                Bound::Stop => SymbolValue::Label { section, frag: end },
                Bound::Size => {
                    let first = self.section_symbol(section);
                    let last = self.fragment_label(section, end, span);
                    let a = self.exprs.alloc(ExprKind::SymId(first), span);
                    let b = self.exprs.alloc(ExprKind::SymId(last), span);
                    let diff = self.exprs.alloc(ExprKind::Binary(BinOp::Sub, b, a), span);
                    SymbolValue::Expr(diff)
                }
            };
            self.symbols.get_mut(id).value = value;
        }
    }
}
