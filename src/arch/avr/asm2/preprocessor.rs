//! Microchip AVR Assembler manual, sections 6.1 and 6.14.
//! Substitute token lists before evaluating operands. A macro can
//! introduce a new call, so rescan the result including adjacent tokens.

use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind, Token};
use crate::source::Span;
use std::collections::HashMap;

pub(super) struct Define {
    // None is object-like. Some(empty) is a zero-argument function.
    params: Option<HashMap<Name, usize>>,
    body: Vec<Token>,
}

impl Assembler {
    pub(super) fn avrasm_define(&mut self, args: &[Token], remove: bool, span: Span) {
        let mut cur = Cursor::new(args);
        let Some((name, _)) = self.expect_name(&mut cur) else {
            return;
        };
        if remove {
            self.avrasm.defines.remove(&name);
            self.expect_end(&mut cur);
            return;
        }
        let mut params = None;
        if !cur.peek().preceded_by_space && cur.eat_punct(Punct::LParen).is_some() {
            let mut names = HashMap::new();
            if cur.eat_punct(Punct::RParen).is_none() {
                loop {
                    let Some((arg, at)) = self.expect_name(&mut cur) else {
                        return;
                    };
                    if names.insert(arg, names.len()).is_some() {
                        self.diags.error(at, "duplicate #define parameter");
                        return;
                    }
                    if cur.eat_punct(Punct::RParen).is_some() {
                        break;
                    }
                    if cur.eat_punct(Punct::Comma).is_none() {
                        self.diags
                            .error(at, "expected `,` or `)` after #define parameter");
                        return;
                    }
                }
            }
            params = Some(names);
        }
        let mut body = cur.rest().to_vec();
        if body.is_empty() {
            body.push(Token {
                kind: TokKind::Int(1),
                span,
                preceded_by_space: true,
            });
        }
        self.avrasm.defines.insert(name, Define { params, body });
    }

    pub(super) fn avrasm_expand(&mut self, args: &[Token]) -> Option<Vec<Token>> {
        let mut input = args.to_vec();
        let mut output = Vec::new();
        for _ in 0..64 {
            let mut changed = false;
            let mut cur = Cursor::new(&input);
            while !cur.at_end() {
                let mut t = cur.advance();
                let Some(name) = t.ident() else {
                    output.push(t);
                    continue;
                };
                match self.interner.get(name) {
                    // DEFINED inspects the binding, not its replacement.
                    "defined" => {
                        output.push(t);
                        if cur.check_punct(Punct::LParen) {
                            output.push(cur.advance());
                        }
                        if !cur.at_end() {
                            output.push(cur.advance());
                        }
                        continue;
                    }
                    "__line__" | "__file__" => {
                        if let Some(file) = self.sm.lookup(t.span.lo) {
                            t.kind = if self.interner.get(name) == "__line__" {
                                TokKind::Int(file.line_col(t.span.lo).line.into())
                            } else {
                                TokKind::Str(
                                    self.pool
                                        .add(file.name.to_string_lossy().as_bytes().to_vec()),
                                )
                            };
                        }
                        output.push(t);
                        continue;
                    }
                    _ => {}
                }
                let Some(def) = self.avrasm.defines.get(&name) else {
                    output.push(t);
                    continue;
                };
                let mut values = Vec::new();
                if let Some(params) = &def.params {
                    if cur.eat_punct(Punct::LParen).is_none() {
                        output.push(t);
                        continue;
                    }
                    let start = cur.pos();
                    let mut depth = 1;
                    while !cur.at_end() && depth != 0 {
                        match cur.advance().kind {
                            TokKind::Punct(Punct::LParen) => depth += 1,
                            TokKind::Punct(Punct::RParen) => depth -= 1,
                            _ => {}
                        }
                    }
                    if depth != 0 {
                        self.diags
                            .error(t.span, "unterminated #define argument list");
                        return None;
                    }
                    values = Cursor::new(&input[start..cur.pos() - 1]).split_commas();
                    if values.len() != params.len() || values.iter().any(|v| v.is_empty()) {
                        self.diags.error(
                            t.span,
                            format!(
                                "macro `{}` requires {} arguments",
                                self.interner.get(name),
                                params.len()
                            ),
                        );
                        return None;
                    }
                }
                changed = true;
                for token in &def.body {
                    let value = token.ident().and_then(|n| def.params.as_ref()?.get(&n));
                    let len = value.map_or(1, |&i| values[i].len());
                    if output.len() + len > 65536 {
                        self.diags.error(t.span, "#define expansion too large");
                        return None;
                    }
                    if let Some(&i) = value {
                        output.extend_from_slice(values[i]);
                    } else {
                        output.push(Token {
                            span: t.span,
                            ..*token
                        });
                    }
                }
            }
            if !changed {
                return Some(output);
            }
            std::mem::swap(&mut input, &mut output);
            output.clear();
        }
        self.diags.error(
            Cursor::new(args).remaining_span(),
            "#define expansion too deep or recursive",
        );
        None
    }
}
