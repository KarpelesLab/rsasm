//! GNU x86 register assignments such as `ptr = (%rdi)` or
//! `.set accumulator, %eax`. Resolve aliases at the use site, before
//! choosing a register or memory form of the instruction.

use crate::assembler::Assembler;
use crate::intern::Name;
use crate::lexer::{Dialect, Punct, TokKind, Token};
use crate::source::Span;
use crate::symbol::{Binding, SymbolValue};

impl Assembler {
    fn x86_alias(&self, name: Name) -> Option<Name> {
        let id = self.symbols.lookup(name)?;
        match self.symbols.get(id).value {
            SymbolValue::Register(reg) => Some(reg),
            _ => None,
        }
    }

    pub(crate) fn x86_register_assignment(
        &mut self,
        name: Name,
        span: Span,
        mut rhs: &[Token],
        once: bool,
    ) -> bool {
        if self.options.dialect != Dialect::Gas || !matches!(self.arch.elf_machine(), 3 | 62) {
            return false;
        }
        while let [open, body @ .., close] = rhs {
            match (open.kind, close.kind) {
                (TokKind::Punct(Punct::LParen), TokKind::Punct(Punct::RParen))
                | (TokKind::Punct(Punct::LBracket), TokKind::Punct(Punct::RBracket)) => rhs = body,
                _ => break,
            }
        }
        let (register, prefixed) = match rhs {
            [pct, t] if pct.is_punct(Punct::Percent) => (t.ident(), true),
            [t] => (t.ident(), false),
            _ => {
                // A register may be assigned directly but cannot become a
                // relocatable expression such as `[rdi+4]` in noprefix mode.
                if !super::requires_register_prefix(&self.arch_state)
                    && let Some(tok) = rhs.iter().find(|tok| {
                        tok.ident().is_some_and(|n| {
                            super::reg::lookup_in_mode(
                                &self.interner.get(n).to_ascii_lowercase(),
                                self.arch_state.bits,
                            )
                            .is_some()
                        })
                    })
                {
                    self.diags
                        .error(tok.span, "invalid use of register in assignment expression");
                    return true;
                }
                return false;
            }
        };
        let Some(register) = register else {
            return false;
        };
        let physical = if !prefixed && let Some(alias) = self.x86_alias(register) {
            alias
        } else {
            if !prefixed && super::requires_register_prefix(&self.arch_state) {
                return false;
            }
            let text = self.interner.get(register).to_ascii_lowercase();
            if super::reg::lookup_in_mode(&text, self.arch_state.bits).is_none() {
                return false;
            }
            self.interner.intern(&text)
        };
        let id = self.symbols.intern(name, span);
        if self.symbols.get(id).binding != Binding::Local {
            self.diags.error(span, "a register alias must remain local");
            return true;
        }
        if self.prepare_assignment(id, span, once) {
            let sym = self.symbols.get_mut(id);
            sym.value = SymbolValue::Register(physical);
            sym.def_span = span;
            sym.redefinable = !once;
            self.symbols.mark_defined(id);
            self.has_x86_aliases = true;
        }
        true
    }

    /// Add the prefix for both syntaxes. GNU noprefix mode accepts either
    /// spelling. An explicitly prefixed operand must name a real register.
    pub(crate) fn expand_x86_registers(&self, operands: &[Token]) -> Option<Vec<Token>> {
        if !self.has_x86_aliases || !matches!(self.arch.elf_machine(), 3 | 62) {
            return None;
        }
        let mut expanded = Vec::new();
        let mut start = 0;
        for (i, tok) in operands.iter().enumerate() {
            if let Some(reg) = tok.ident().and_then(|n| self.x86_alias(n))
                && (i == 0 || !operands[i - 1].is_punct(Punct::Percent))
            {
                expanded.extend_from_slice(&operands[start..i]);
                expanded.push(Token {
                    kind: TokKind::Punct(Punct::Percent),
                    ..*tok
                });
                expanded.push(Token {
                    kind: TokKind::Ident(reg),
                    preceded_by_space: false,
                    ..*tok
                });
                start = i + 1;
            }
        }
        if start == 0 {
            return None;
        }
        expanded.extend_from_slice(&operands[start..]);
        Some(expanded)
    }
}
