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
