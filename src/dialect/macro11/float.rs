//! Floating operands use decimal even in an octal source file.
use super::*;
use crate::arch::dec_float;

impl<'a> Line<'a> {
    fn digits(&mut self) {
        self.take(self.rest.bytes().take_while(u8::is_ascii_digit).count());
    }

    fn number(&mut self) -> &'a str {
        let text = self.rest;
        if self.rest.starts_with(['+', '-']) {
            self.bump();
        }
        self.digits();
        if self.eat('.') {
            self.digits();
        }
        if self.rest.starts_with(['e', 'E']) {
            self.bump();
            if self.rest.starts_with(['+', '-']) {
                self.bump();
            }
            self.digits();
        }
        &text[..text.len() - self.rest.len()]
    }
}

impl Assembler {
    pub(super) fn macro11_float_word(&mut self, line: &mut Line<'_>) -> Option<TokKind> {
        line.skip();
        let start = line.pos;
        let text = line.number();
        let Some(word) = dec_float::encode(text, 1, self.macro11.fpt) else {
            self.diags.error(
                line.span(start),
                "invalid or out-of-range FP11 floating literal",
            );
            return None;
        };
        Some(TokKind::Int(word))
    }

    pub(super) fn macro11_operands(&mut self, line: &mut Line<'_>, op: &str) -> Option<Vec<Token>> {
        let floating = matches!(
            op,
            "tstf"
                | "tstd"
                | "mulf"
                | "muld"
                | "modf"
                | "modd"
                | "addf"
                | "addd"
                | "ldf"
                | "ldd"
                | "subf"
                | "subd"
                | "cmpf"
                | "cmpd"
                | "divf"
                | "divd"
                | "ldcfd"
                | "ldcdf"
        );
        let mut trial = *line;
        let start = line.pos;
        if floating && trial.eat('#') {
            let hash = trial.token(start, TokKind::Punct(Punct::Hash), false);
            trial.skip();
            let number = trial.rest.strip_prefix(['+', '-']).unwrap_or(trial.rest);
            let digits = number.strip_prefix('.').unwrap_or(number);
            if digits.starts_with(|c: char| c.is_ascii_digit()) {
                let start = trial.pos;
                let value = self.macro11_float_word(&mut trial)?;
                let mut tokens = vec![hash, trial.token(start, value, false)];
                *line = trial;
                line.skip();
                if !line.done() && !line.rest.starts_with(',') {
                    self.diags
                        .error(line.span(start), "expected a single FP11 numeric literal");
                    return None;
                }
                tokens.extend(self.macro11_tokens(line, false, false)?);
                return Some(tokens);
            }
        }
        self.macro11_tokens(line, matches!(op, ".word" | ".byte"), false)
    }

    pub(super) fn macro11_floats(&mut self, stmt: &Statement, words: u32) {
        for text in self.arg_text(stmt).split(',') {
            let Some(n) = dec_float::encode(text.trim(), words, self.macro11.fpt) else {
                self.diags
                    .error(stmt.span, "invalid or out-of-range FP11 floating literal");
                return;
            };
            for i in (0..words).rev() {
                self.emit_bytes(&((n >> (16 * i)) as u16).to_le_bytes(), stmt.span);
            }
        }
    }
}
