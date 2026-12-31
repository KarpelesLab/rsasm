//! CC-RX string functions (R20UT3248EJ0115, pages 490–492).
//!
//! Fold the innermost calls after macro substitution, before the assembler
//! consumes the statement. This lets .LEN and .INSTR be terms in repeat
//! counts and conditional expressions as well as instruction operands.
//! .SUBSTR yields a string token, as if the user wrote it in a .BYTE list.

use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::lexer::{Punct, TokKind, Token};
use crate::parser::Statement;
use crate::source::Span;

#[derive(Copy, Clone, PartialEq, Eq)]
enum Function {
    Len,
    Instr,
    Substr,
}

impl Function {
    fn parse(word: &str) -> Option<Self> {
        if word.eq_ignore_ascii_case(".len") {
            Some(Self::Len)
        } else if word.eq_ignore_ascii_case(".instr") {
            Some(Self::Instr)
        } else if word.eq_ignore_ascii_case(".substr") {
            Some(Self::Substr)
        } else {
            None
        }
    }
}

impl Assembler {
    pub(super) fn ccrx_strings(&mut self, stmt: &mut Statement) {
        let tokens = &mut stmt.toks;
        let mut stack = Vec::new();
        let mut write = stmt.args;
        for read in stmt.args..tokens.len() {
            let tok = tokens[read];
            if tok.is_punct(Punct::LBrace) {
                let func = write
                    .checked_sub(1)
                    .filter(|&i| i >= stmt.args)
                    .and_then(|i| {
                        let name = tokens[i].ident()?;
                        Some((i, Function::parse(self.interner.get(name))?))
                    });
                stack.push(func);
            } else if tok.is_punct(Punct::RBrace)
                && let Some(Some((start, func))) = stack.pop()
            {
                let span = tokens[start].span.to(tok.span);
                let args = &tokens[start + 2..write];
                tokens[start].kind = self
                    .ccrx_string_call(func, args, span)
                    .unwrap_or(TokKind::Int(0));
                tokens[start].span = span;
                write = start + 1;
                continue;
            }
            tokens[write] = tok;
            write += 1;
        }
        tokens.truncate(write);
        if let Some((i, _)) = stack.into_iter().flatten().next() {
            self.diags
                .error(tokens[i].span, "missing `}` in CC-RX string function");
        }
    }

    /// A single-quoted argument was already substituted by the macro
    /// expander. Read its original text because a character constant's
    /// packed integer loses leading zeros and bytes past the eighth.
    fn ccrx_text(&self, tokens: &[Token]) -> Option<&str> {
        let [token] = tokens else { return None };
        match token.kind {
            TokKind::Str(i) => std::str::from_utf8(self.pool.get(i)).ok(),
            TokKind::Int(_) => self
                .sm
                .span_text(token.span)
                .strip_prefix('\'')?
                .strip_suffix('\''),
            _ => None,
        }
    }

    fn ccrx_position(&mut self, tokens: &[Token], label: &str) -> Option<usize> {
        let mut cur = Cursor::new(tokens);
        let e = self.parse_expr(&mut cur)?;
        self.expect_end(&mut cur);
        let n = self.eval_absolute(e, label)?;
        match usize::try_from(n) {
            Ok(n) => Some(n),
            Err(_) => {
                self.diags
                    .error(self.exprs.span(e), format!("invalid {label}"));
                None
            }
        }
    }

    fn ccrx_string_call(
        &mut self,
        func: Function,
        tokens: &[Token],
        span: Span,
    ) -> Option<TokKind> {
        let args = Cursor::new(tokens).split_commas();
        let count = if func == Function::Len { 1 } else { 3 };
        if args.len() != count || args.iter().any(|a| a.is_empty()) {
            self.diags.error(
                span,
                format!("expected {count} argument(s) in CC-RX string function"),
            );
            return None;
        }
        let (start, len) = match func {
            Function::Len => (1, 0),
            Function::Instr => (self.ccrx_position(args[2], "search start")?, 0),
            Function::Substr => (
                self.ccrx_position(args[1], "substring start")?,
                self.ccrx_position(args[2], "substring length")?,
            ),
        };
        let Some(start) = start.checked_sub(1) else {
            self.diags.error(span, "CC-RX string positions start at 1");
            return None;
        };
        let Some(text) = self.ccrx_text(args[0]) else {
            self.diags.error(span, "expected a quoted string");
            return None;
        };
        if func == Function::Len {
            return Some(TokKind::Int(text.chars().count() as u64));
        }
        if func == Function::Instr {
            let Some(pattern) = self.ccrx_text(args[1]) else {
                self.diags.error(span, "expected a quoted search string");
                return None;
            };
            let matched = text.char_indices().nth(start).and_then(|(i, _)| {
                let suffix = &text[i..];
                let at = suffix.find(pattern)?;
                Some(start + suffix[..at].chars().count() + 1)
            });
            return Some(TokKind::Int(matched.unwrap_or(0) as u64));
        }
        // Positions are one-based. Empty or out-of-bounds extractions
        // produce a numeric zero, not an empty string.
        if len == 0 || len > text.len() {
            return Some(TokKind::Int(0));
        }
        let Some((i, _)) = text.char_indices().nth(start) else {
            return Some(TokKind::Int(0));
        };
        let suffix = &text[i..];
        let mut chars = suffix.chars();
        if chars.nth(len - 1).is_none() {
            return Some(TokKind::Int(0));
        }
        let bytes = suffix.as_bytes()[..suffix.len() - chars.as_str().len()].to_vec();
        Some(TokKind::Str(self.pool.add(bytes)))
    }
}
