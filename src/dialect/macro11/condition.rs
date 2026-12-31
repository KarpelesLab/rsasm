//! Conditional assembly, DEC MACRO-11 §6.9.
use super::*;

impl<'a> Line<'a> {
    pub(super) fn separator(&mut self) -> bool {
        let before = self.pos;
        self.skip();
        if self.eat(',') {
            self.skip();
        }
        self.pos != before
    }

    // A macro argument can contain separators inside paired brackets or
    // between arbitrary matching delimiters following a circumflex.
    pub(super) fn argument(&mut self) -> Option<&'a str> {
        if self.eat('<') {
            let text = self.rest;
            let mut depth = 1;
            while let Some(c) = self.bump() {
                match c {
                    '<' => depth += 1,
                    '>' => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(&text[..text.len() - self.rest.len() - 1]);
                        }
                    }
                    _ => {}
                }
            }
            None
        } else if self.eat('^') {
            let delim = self.bump()?;
            let value = self.take(self.rest.find(delim)?);
            self.bump();
            Some(value)
        } else {
            Some(
                self.take(
                    self.rest
                        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
                        .unwrap_or(self.rest.len()),
                ),
            )
        }
    }

    // Preserve punctuation in single/double character literals when
    // locating the separator before an immediate conditional's statement.
    fn test_expr(&mut self, immediate: bool) -> Line<'a> {
        let mut expr = *self;
        while !self.done() && (!immediate || !self.rest.starts_with(',')) {
            match self.bump() {
                Some('\'') => {
                    self.bump();
                }
                Some('"') => {
                    self.bump();
                    self.bump();
                }
                _ => {}
            }
        }
        expr.rest = &expr.rest[..(self.pos - expr.pos) as usize];
        expr
    }
}

impl Assembler {
    pub(super) fn macro11_condition(&mut self, line: &mut Line<'_>, immediate: bool) -> bool {
        let start = line.pos;
        let Some(value) = self.macro11_test(line, immediate) else {
            self.diags
                .error(line.span(start), "invalid MACRO-11 conditional test");
            return false;
        };
        if immediate {
            if !line.separator() || line.done() {
                self.diags
                    .error(line.span(start), "expected a statement after .IIF");
                return false;
            }
        } else {
            line.skip();
            if !line.done() {
                self.diags
                    .error(line.span(start), "unexpected text after .IF condition");
                return false;
            }
        }
        value
    }

    fn macro11_test(&mut self, line: &mut Line<'_>, immediate: bool) -> Option<bool> {
        line.skip();
        let cond = line.word().to_ascii_uppercase();
        if matches!(cond.as_str(), "P1" | "P2") {
            // rsasm has a single source pass. Select the emission pass.
            return Some(cond == "P2");
        }
        if !line.separator() {
            return None;
        }
        match cond.as_str() {
            "B" | "NB" => {
                let arg = line.argument()?;
                Some(arg.is_empty() == (cond == "B"))
            }
            "IDN" | "DIF" => {
                let a = line.argument()?;
                if !line.separator() {
                    return None;
                }
                let b = line.argument()?;
                let equal = if self.macro11.lcm {
                    a == b
                } else {
                    a.eq_ignore_ascii_case(b)
                };
                Some(equal == (cond == "IDN"))
            }
            "DF" | "NDF" | "EQ" | "NE" | "GT" | "GE" | "LT" | "LE" => {
                let mut input = if immediate
                    && matches!(cond.as_str(), "DF" | "NDF")
                    && !line.rest.starts_with('<')
                {
                    let mut test = *line;
                    line.word();
                    loop {
                        let mut more = *line;
                        more.skip();
                        if !more.eat('!') && !more.eat('&') {
                            break;
                        }
                        more.skip();
                        if more.word().is_empty() {
                            return None;
                        }
                        *line = more;
                    }
                    test.rest = &test.rest[..(line.pos - test.pos) as usize];
                    test
                } else {
                    line.test_expr(immediate)
                };
                let mut tokens = self.macro11_tokens(&mut input, false, false)?;
                if tokens.is_empty() {
                    return None;
                }
                if matches!(cond.as_str(), "DF" | "NDF") {
                    for tok in &mut tokens {
                        if let Some(name) = tok.ident() {
                            let defined = self
                                .symbols
                                .lookup(name)
                                .is_some_and(|id| self.symbols.get(id).is_defined())
                                || (!self.macro11.disable_reg
                                    && default_register(self.interner.get(name)).is_some());
                            tok.kind = TokKind::Int(u64::from(defined));
                        } else if !matches!(
                            tok.kind,
                            TokKind::Punct(
                                Punct::Amp | Punct::Pipe | Punct::LParen | Punct::RParen
                            )
                        ) {
                            return None;
                        }
                    }
                }
                let mut cur = Cursor::new(&tokens);
                let expr = self.parse_expr(&mut cur)?;
                self.expect_end(&mut cur);
                let n = self.eval_absolute(expr, "a conditional expression")? as i16;
                Some(match cond.as_str() {
                    "DF" | "NE" => n != 0,
                    "NDF" | "EQ" => n == 0,
                    "GT" => n > 0,
                    "GE" => n >= 0,
                    "LT" => n < 0,
                    _ => n <= 0,
                })
            }
            _ => None,
        }
    }
}
