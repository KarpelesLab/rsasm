//! The ca65 local label rules are applied to executed statements. A skipped
//! conditional or an unexpanded macro body cannot advance either counter.

mod scopes;
pub(crate) use scopes::{Scopes, join_names};

use crate::diag::DiagBag;
use crate::intern::{Interner, Name};
use crate::lexer::TokKind;
use crate::parser::{Body, LabelDef, Statement};
use crate::source::Span;

pub(crate) fn mos(cpu: &str) -> bool {
    matches!(
        cpu,
        "6502"
            | "65c02"
            | "65sc02"
            | "r65c02"
            | "65ce02"
            | "4510"
            | "6502dtv"
            | "45gs02"
            | "huc6280"
            | "65802"
            | "65816"
    )
}

const PREFIX: &str = ".L\0ca65.";

pub(crate) fn local_name(name: &str) -> Option<&str> {
    name.strip_prefix(PREFIX)?.split_once('.').map(|(_, n)| n)
}

#[derive(Default)]
pub(crate) struct Labels {
    scope: u64,
    unnamed: u64,
    pub(crate) used: bool,
    pub(crate) scopes: Option<Box<Scopes>>,
    sizes: std::collections::HashMap<Name, TokKind>,
}

impl Labels {
    pub(crate) fn resolve(
        &mut self,
        stmt: &mut Statement,
        names: &mut Interner,
        diags: &mut DiagBag,
    ) -> bool {
        let mut scoped = self.scopes.is_some()
            || matches!(stmt.body, Some(Body::Directive { name, .. }) if scopes::directive(names.get(name)));
        for label in &mut stmt.labels {
            if let LabelDef::Named(name, span) = label {
                scoped |= names.get(*name).contains("::");
                self.define(name, *span, names, diags);
            }
        }
        // A non-local assignment can refer to the preceding cheap locals
        // on its right-hand side. Its own scope starts afterwards.
        let mut new_scope = false;
        if let Some(Body::Assign { name, span }) = &mut stmt.body {
            scoped |= names.get(*name).contains("::");
            if names.get(*name).starts_with('@') {
                self.cheap(name, *span, names, diags);
            } else {
                new_scope = true;
            }
        }
        for tok in &mut stmt.toks[stmt.args..] {
            let TokKind::Ident(name) = &mut tok.kind else {
                continue;
            };
            let text = names.get(*name);
            if text.contains("::") || text.eq_ignore_ascii_case(".sizeof") {
                scoped = true;
            } else if text.starts_with('@') {
                self.cheap(name, tok.span, names, diags);
            } else if let Some(signs) = text.strip_prefix(':') {
                // :+ counts from the next label, :- from the current one.
                let distance = signs.len() as u64;
                let n = if signs.starts_with('+') {
                    self.unnamed + distance
                } else if distance <= self.unnamed {
                    self.unnamed + 1 - distance
                } else {
                    diags.error(tok.span, format!("no matching unnamed label for `{text}`"));
                    continue;
                };
                self.used = true;
                *name = names.intern(&format!("{PREFIX}{n}.:"));
            }
        }
        if new_scope {
            self.scope += 1;
        }
        scoped
    }

    fn define(&mut self, name: &mut Name, span: Span, names: &mut Interner, diags: &mut DiagBag) {
        let text = names.get(*name);
        if text == ":" {
            self.unnamed += 1;
            *name = names.intern(&format!("{PREFIX}{}.:", self.unnamed));
        } else if text.starts_with('@') {
            self.cheap(name, span, names, diags);
        } else {
            self.scope += 1;
        }
    }

    fn cheap(&mut self, name: &mut Name, span: Span, names: &mut Interner, diags: &mut DiagBag) {
        let text = names.get(*name);
        if self.scope == 0 {
            diags.error(
                span,
                "a cheap local label requires a preceding non-local symbol",
            );
        } else if text == "@" {
            diags.error(span, "expected a name after `@`");
        } else {
            self.used = true;
            *name = names.intern(&format!("{PREFIX}{}.{text}", self.scope));
        }
    }
}

/// A ca65 label describes the bytes on its own statement. A label on a
/// line by itself therefore has size zero. Snapshot ordinary bytes before
/// the next statement can merge more data into the same fragment.
pub(crate) fn remember_size(
    asm: &mut crate::assembler::Assembler,
    id: crate::symbol::SymbolId,
    span: Span,
) {
    use crate::expr::{BinOp, ExprKind};
    use crate::section::FragKind;
    use crate::symbol::SymbolValue;
    let symbol = asm.symbols.get(id);
    let SymbolValue::Label { section, frag } = symbol.value else {
        return;
    };
    let name = symbol.name;
    let Some(frags) = asm.section(section).frags.get(frag as usize..) else {
        return;
    };
    let fixed = frags.iter().try_fold(0u64, |total, f| {
        let n = match f.kind {
            FragKind::Bytes { .. } if f.is_plain_data() => f.size(),
            FragKind::Space { size, .. } => {
                u64::try_from(asm.eval_ref(size).ok()?.as_abs()?).ok()?
            }
            _ => return None,
        };
        total.checked_add(n)
    });
    let kind = if let Some(n) = fixed {
        TokKind::Int(n)
    } else if section == asm.cur {
        // Branch relaxation and alignment determine the final boundaries.
        let end = asm.anon_label(span);
        let start = asm.exprs.alloc(ExprKind::SymId(id), span);
        let end = asm.exprs.alloc(ExprKind::SymId(end), span);
        let e = asm
            .exprs
            .alloc(ExprKind::Binary(BinOp::Sub, end, start), span);
        let key = asm
            .interner
            .intern(&format!(".L\0labelsize.{}", asm.interner.get(name)));
        asm.set_symbol(key, e, span);
        TokKind::Ident(key)
    } else {
        return;
    };
    asm.ca65_labels.sizes.insert(name, kind);
}
