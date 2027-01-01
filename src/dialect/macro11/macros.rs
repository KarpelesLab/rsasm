//! MACRO-11 chapter 7. Text substitution precedes expression parsing,
//! so the same formal can stand for a register, a label or a whole list.
use super::*;
use crate::macros::{MacroDef, MacroParam};

fn valid(name: &str) -> bool {
    !name.is_empty() && !name.as_bytes()[0].is_ascii_digit() && name.chars().all(name_char)
}

fn key(name: &str) -> String {
    name.chars()
        .take(6)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn substitute(body: &str, bindings: &HashMap<String, String>) -> String {
    let mut src = Line { rest: body, pos: 0 };
    let mut text = String::with_capacity(body.len());
    while !src.rest.is_empty() {
        let word = src.word();
        if word.is_empty() {
            text.push(src.bump().unwrap());
        } else if let Some(arg) = bindings.get(&key(word)) {
            // §7.3.7. One adjacent apostrophe joins two pieces of
            // text. A doubled apostrophe leaves a character literal.
            if body[..src.pos as usize - word.len()].ends_with('\'') && text.ends_with('\'') {
                text.pop();
            }
            text.push_str(arg);
            src.eat('\'');
        } else {
            text.push_str(word);
        }
    }
    text
}

struct Argument<'a> {
    keyword: Option<&'a str>,
    value: &'a str,
    pos: u32,
}

impl<'a> Line<'a> {
    fn arguments(&mut self) -> Option<Vec<Argument<'a>>> {
        self.skip();
        let mut args = vec![];
        if self.done() {
            return Some(args);
        }
        loop {
            let mut trial = *self;
            let name = trial.word();
            let keyword = if valid(name) && trial.eat('=') {
                *self = trial;
                Some(name)
            } else {
                None
            };
            let pos = self.pos
                + match self.rest.chars().next() {
                    Some('<') => 1,
                    Some('^') => 1 + self.rest.chars().nth(1)?.len_utf8() as u32,
                    _ => 0,
                };
            let value = self.argument()?;
            args.push(Argument {
                keyword,
                value,
                pos,
            });
            let before = self.pos;
            self.skip();
            if self.eat(',') {
                self.skip();
            } else if self.done() {
                break;
            } else if self.pos == before {
                return None;
            }
        }
        Some(args)
    }
}

impl Assembler {
    pub(crate) fn macro11_define(&mut self, stmt: &Statement, body: String) {
        let text = self.arg_text(stmt);
        let mut line = Line {
            rest: &text,
            pos: stmt.span.lo,
        };
        let name = line.word();
        if !valid(name) || (!line.done() && !line.separator()) {
            self.diags
                .error(stmt.span, "expected a MACRO-11 macro name");
            return;
        }
        let Some(args) = line.arguments() else {
            self.diags
                .error(stmt.span, "malformed MACRO-11 parameter list");
            return;
        };
        let mut params: Vec<MacroParam> = vec![];
        for Argument {
            keyword,
            value: word,
            ..
        } in args
        {
            let name = keyword.unwrap_or(word);
            let plain = name.trim_start_matches('?');
            if !valid(plain)
                || name.matches('?').count() > 1
                || params
                    .iter()
                    .any(|p| p.name.trim_start_matches('?') == key(plain))
            {
                self.diags
                    .error(stmt.span, format!("invalid or duplicate parameter {name}"));
                return;
            }
            params.push(MacroParam {
                name: format!(
                    "{}{}",
                    if name.starts_with('?') { "?" } else { "" },
                    key(plain)
                ),
                default: keyword.map(|_| word.to_string()),
                required: false,
                vararg: false,
            });
        }
        let name = self.interner.intern(&key(name).to_ascii_lowercase());
        self.macros.insert(
            name,
            MacroDef {
                name,
                params: params.into(),
                body: body.into(),
                def_span: stmt.span,
                instances: 0,
            },
        );
    }

    fn macro11_argument(&mut self, value: &str, pos: u32) -> Option<String> {
        let Some(expr) = value.strip_prefix('\\') else {
            return Some(value.to_owned());
        };
        let mut line = Line {
            rest: expr,
            pos: pos + 1,
        };
        let toks = self.macro11_tokens(&mut line, false, false)?;
        let mut cur = Cursor::new(&toks);
        let e = self.parse_expr(&mut cur)?;
        self.expect_end(&mut cur);
        let n = self.eval_absolute(e, "a numeric macro argument")? as u16;
        Some(match self.macro11.radix.unwrap_or(8) {
            2 => format!("{n:b}"),
            10 => n.to_string(),
            16 => format!("{n:X}"),
            _ => format!("{n:o}"),
        })
    }

    pub(crate) fn macro11_call(
        &mut self,
        def: &MacroDef,
        stmt: &Statement,
        text: &str,
    ) -> Option<(usize, String)> {
        let start = stmt.toks.first().map_or(stmt.span.hi, |t| t.span.lo);
        let mut line = Line {
            rest: text,
            pos: start,
        };
        let Some(args) = line.arguments() else {
            self.diags
                .error(stmt.span, "malformed MACRO-11 argument list");
            return None;
        };
        let mut narg = 0;
        let mut bindings = HashMap::new();
        for Argument {
            keyword,
            value: arg,
            pos,
        } in args
        {
            let mut value = self.macro11_argument(arg, pos)?;
            let named = keyword.map(key).filter(|name| {
                def.params
                    .iter()
                    .any(|p| p.name.trim_start_matches('?') == name)
            });
            let name = if let Some(name) = named {
                name
            } else {
                if let Some(k) = keyword {
                    value = format!("{k}={value}");
                }
                let Some(p) = def.params.get(narg) else {
                    self.diags.error(stmt.span, "too many MACRO-11 arguments");
                    return None;
                };
                narg += 1;
                p.name.trim_start_matches('?').to_string()
            };
            bindings.insert(name, value);
        }
        for p in def.params.iter() {
            let name = p.name.trim_start_matches('?');
            let value = bindings
                .entry(name.to_owned())
                .or_insert_with(|| p.default.clone().unwrap_or_default());
            if value.is_empty() && p.name.starts_with('?') {
                let n = 30000 + self.macro11.generated;
                if n > 65535 {
                    self.diags
                        .error(stmt.span, "out of automatic local symbols");
                    return None;
                }
                *value = format!("{n}$");
                self.macro11.generated += 1;
            }
        }
        Some((narg, substitute(&def.body, &bindings)))
    }

    pub(crate) fn macro11_irp(
        &mut self,
        stmt: &Statement,
        chars: bool,
        body: &str,
    ) -> Option<String> {
        let text = self.arg_text(stmt);
        let mut line = Line {
            rest: &text,
            pos: stmt.span.lo,
        };
        let name = line.word();
        if !valid(name) || !line.separator() {
            self.diags
                .error(stmt.span, "expected a parameter and repeat list");
            return None;
        }
        let Some(list) = line.argument() else {
            self.diags
                .error(stmt.span, "malformed MACRO-11 repeat list");
            return None;
        };
        line.skip();
        if !line.done() {
            self.diags
                .error(stmt.span, "trailing text after repeat list");
            return None;
        }
        let mut output = String::new();
        let mut emit = |word: String| {
            output.push_str(&substitute(body, &HashMap::from([(key(name), word)])));
            output.push('\n');
        };
        if chars {
            for c in list.chars() {
                emit(c.to_string());
            }
        } else {
            let mut line = Line { rest: list, pos: 0 };
            let Some(args) = line.arguments() else {
                self.diags
                    .error(stmt.span, "malformed MACRO-11 repeat argument");
                return None;
            };
            for Argument { keyword, value, .. } in args {
                emit(keyword.map_or_else(|| value.to_string(), |k| format!("{k}={value}")));
            }
        }
        Some(output)
    }

    pub(super) fn macro11_attr(&mut self, stmt: &Statement, op: &str) {
        let mut cur = stmt.arg_cursor();
        let Some((name, span)) = self.expect_name(&mut cur) else {
            return;
        };
        let value = match op {
            ".narg" => {
                let Some(n) = self.macro11.narg else {
                    self.diags.error(span, ".NARG outside a macro");
                    return;
                };
                self.expect_end(&mut cur);
                n as u64
            }
            ".nchr" => {
                let TokKind::Int(n) = cur.peek().kind else {
                    return;
                };
                n
            }
            _ => {
                if self.macro11.narg.is_none() {
                    self.diags.error(span, ".NTYPE outside a macro");
                    return;
                }
                cur.eat_punct(Punct::Comma);
                // CLR's low six bits hold the mode of its only operand.
                // Ask the real encoder to classify it and discard the bytes.
                let clr = self.interner.intern("clr");
                let Some((v, _, _)) = self.assemble_instruction(cur.rest(), clr, span, stmt.span)
                else {
                    return;
                };
                let Some(byte) = v.first().and_then(|v| v.bytes.first()) else {
                    return;
                };
                u64::from(byte & 0o77)
            }
        };
        let e = self.exprs.int(value, span);
        self.set_symbol(name, e, span);
    }

    pub(super) fn macro11_nchr(&mut self, line: &mut Line<'_>) -> Option<Vec<Token>> {
        let start = line.pos;
        let word = line.word();
        if !valid(word) || !line.separator() {
            self.diags
                .error(line.span(start), "expected .NCHR symbol and string");
            return None;
        }
        let name = self.macro11_symbol(word, line.span(start));
        let token = line.token(start, TokKind::Ident(name), true);
        let at = line.pos;
        let Some(value) = line.argument() else {
            self.diags.error(line.span(start), "unclosed .NCHR string");
            return None;
        };
        line.skip();
        if !line.done() {
            self.diags
                .error(line.span(start), "trailing text after .NCHR string");
            return None;
        }
        Some(vec![
            token,
            line.token(at, TokKind::Int(value.chars().count() as u64), true),
        ])
    }
}
