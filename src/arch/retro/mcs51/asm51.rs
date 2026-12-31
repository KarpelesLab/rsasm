//! Intel ASM51 controls and register banks for the 8-bit dialect.

use crate::assembler::Assembler;
use crate::lexer::{Dialect, Punct};
use crate::parser::{Body, Statement};
use crate::source::Span;
use crate::symbol::{SymbolId, SymbolValue};

/// With no device definitions, CY is an ordinary user symbol. The
/// register C remains available for instructions that take the carry.
pub(crate) const NOMOD51: u64 = 1;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) prelude: Span,
    module: Option<bool>,
    started: bool,
}

impl State {
    pub(crate) fn no_module(&self) -> bool {
        self.module == Some(false)
    }

    fn predefined(&self, span: Span) -> bool {
        (self.prelude.lo..self.prelude.hi).contains(&span.lo)
    }
}

impl Assembler {
    pub(crate) fn asm51_active(&self) -> bool {
        self.options.dialect == Dialect::EightBit && matches!(self.arch.name(), "8051" | "8052")
    }

    /// MOD51 and NOMOD51 are primary controls. Only the backend's own
    /// predefined names can disappear, before the program has used them.
    pub(crate) fn asm51_control(&mut self, stmt: &Statement) -> bool {
        if self.asm51.predefined(stmt.span) {
            // Switching from the 8051 to the 8052 may introduce a Timer 2
            // name that the program's own device header already supplied.
            return matches!(stmt.body, Some(Body::Assign { name, .. })
                if self.symbols.lookup(name).is_some_and(|id| self.symbols.get(id).is_defined()));
        }
        let [dollar, word, tail @ ..] = stmt.toks.as_slice() else {
            self.asm51.started |= !stmt.toks.is_empty();
            return false;
        };
        if !dollar.is_punct(Punct::Dollar) {
            self.asm51.started = true;
            return false;
        }
        let module = match word
            .ident()
            .map(|n| self.interner.get(n).to_ascii_lowercase())
            .as_deref()
        {
            Some("mod51") => true,
            Some("nomod51") => false,
            _ => return false,
        };
        if !tail.is_empty() {
            self.diags.error(
                tail[0].span,
                "unexpected operand after ASM51 module control",
            );
        } else if self.asm51.started {
            self.diags
                .error(stmt.span, "ASM51 module control must precede the program");
        } else if self.asm51.module.is_some() {
            self.diags
                .error(stmt.span, "duplicate ASM51 module control");
        } else {
            self.asm51.module = Some(module);
            if !module {
                self.arch_state.private |= NOMOD51;
                for i in 0..self.symbols.len() {
                    let sym = self.symbols.get_mut(SymbolId(i as u32));
                    if self.asm51.predefined(sym.def_span) {
                        sym.value = SymbolValue::Undefined;
                    }
                }
            }
        }
        true
    }

    /// AS's stddef51.inc selects one of the CPU's four register banks.
    /// A bank switch affects subsequent ARn operands and emits no bytes.
    pub(crate) fn asm51_using(&mut self, stmt: &Statement) {
        let mut cur = stmt.arg_cursor();
        let Some(e) = self.parse_expr(&mut cur) else {
            return;
        };
        self.expect_end(&mut cur);
        let Some(bank) = self.eval_absolute(e, "a USING register bank") else {
            return;
        };
        if !(0..=3).contains(&bank) {
            self.diags.error(
                self.exprs.span(e),
                "USING requires a register bank from 0 to 3",
            );
            return;
        }
        for n in 0..8 {
            let value = self.exprs.int((bank * 8 + n) as u64, stmt.span);
            for prefix in ["AR", "ar"] {
                let name = self.interner.intern(&format!("{prefix}{n}"));
                self.set_symbol(name, value, stmt.span);
            }
        }
    }
}
