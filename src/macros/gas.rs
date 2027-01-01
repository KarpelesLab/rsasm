//! GNU as reads macro operands as text. In particular, a comma can mark an
//! omitted argument, and a quoted argument can hold an entire statement.

use super::{MacroDef, MacroParam};
use crate::assembler::Assembler;
use crate::parser::Statement;

fn name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '$')
}

fn split_name(text: &str) -> (&str, &str) {
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        return ("", text);
    }
    text.split_at(text.find(|c| !name_char(c)).unwrap_or(text.len()))
}

/// A single comma after the name separates it from the first argument.
/// Subsequent commas belong to the list, including leading blank values.
pub(crate) fn header(text: &str) -> (&str, &str) {
    let (name, rest) = split_name(text.trim_start());
    let rest = rest.trim_start();
    (name, rest.strip_prefix(',').unwrap_or(rest).trim_start())
}

pub(crate) struct Arguments<'a> {
    asm: &'a mut Assembler,
    stmt: &'a Statement,
    rest: &'a str,
}

impl<'a> Arguments<'a> {
    pub(crate) fn new(asm: &'a mut Assembler, stmt: &'a Statement, text: &'a str) -> Self {
        Self {
            asm,
            stmt,
            rest: text.trim_start(),
        }
    }

    fn error(&mut self, msg: impl Into<String>) {
        self.asm.diags.error(self.stmt.span, msg);
    }

    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(c) {
            self.rest = rest.trim_start();
            true
        } else {
            false
        }
    }

    pub(crate) fn params(mut self) -> Option<Vec<MacroParam>> {
        let mut params: Vec<MacroParam> = Vec::new();
        while !self.rest.is_empty() {
            let (name, tail) = split_name(self.rest);
            if name.is_empty() {
                self.error("expected a macro parameter name");
                return None;
            }
            if params.iter().any(|p| p.name == name) {
                self.error(format!("duplicate parameter `{name}`"));
                return None;
            }
            if params.last().is_some_and(|p| p.vararg) {
                self.error(format!("`{name}` follows a `:vararg` parameter"));
                return None;
            }
            self.rest = tail;
            let mut p = MacroParam {
                name: name.to_string(),
                default: None,
                required: false,
                vararg: false,
            };
            if self.eat(':') {
                let (qualifier, tail) = split_name(self.rest);
                self.rest = tail;
                match qualifier {
                    "req" => p.required = true,
                    "vararg" => p.vararg = true,
                    other => {
                        self.error(format!("unknown parameter qualifier `:{other}`"));
                        return None;
                    }
                }
            }
            if self.eat('=') {
                let value = self.value()?;
                if p.required {
                    self.asm.diags.warning(
                        self.stmt.span,
                        format!("ignoring the default for required parameter `{name}`"),
                    );
                } else {
                    p.default = Some(value);
                }
            }
            self.eat(',');
            params.push(p);
        }
        Some(params)
    }

    pub(crate) fn bind(mut self, def: &MacroDef) -> Option<Vec<(String, String)>> {
        let mut values = vec![String::new(); def.params.len()];
        let mut positional = 0;
        let mut named = false;
        while !self.rest.is_empty() {
            let (name, tail) = split_name(self.rest);
            let tail = tail.trim_start();
            if !name.is_empty()
                && let Some(value) = tail.strip_prefix('=')
            {
                named = true;
                let Some(index) = def.params.iter().position(|p| p.name == name) else {
                    self.error(format!("unknown macro argument `{name}`"));
                    return None;
                };
                if !values[index].is_empty() {
                    self.asm.diags.warning(
                        self.stmt.span,
                        format!("macro argument `{name}` was already specified"),
                    );
                }
                self.rest = value.trim_start();
                values[index] = self.value()?;
            } else {
                if named {
                    self.error("positional argument after a named macro argument");
                    return None;
                }
                let Some(param) = def.params.get(positional) else {
                    self.error(format!(
                        "too many arguments for macro `{}`",
                        self.asm.interner.get(def.name)
                    ));
                    return None;
                };
                if param.vararg {
                    values[positional] = self.rest.to_string();
                    break;
                }
                values[positional] = self.value()?;
                positional += 1;
            }
            self.eat(',');
        }
        let mut out = Vec::with_capacity(values.len());
        for (p, mut value) in def.params.iter().zip(values) {
            if value.is_empty() {
                if p.required {
                    self.error(format!(
                        "macro `{}` requires an argument for `{}`",
                        self.asm.interner.get(def.name),
                        p.name
                    ));
                    return None;
                }
                if let Some(default) = &p.default {
                    value.clone_from(default);
                }
            }
            out.push((p.name.clone(), value));
        }
        Some(out)
    }

    fn value(&mut self) -> Option<String> {
        if self.rest.starts_with('"') {
            return self.quoted();
        }
        // Blanks can separate arguments. As in the GNU input scrubber,
        // keep arithmetic with intervening whitespace together.
        let mut depth = 0usize;
        let mut value = String::new();
        let mut inside = false;
        let mut escaped = false;
        let operators = [
            '+', '-', '*', '/', '%', '&', '|', '^', '~', '!', '<', '>', '=',
        ];
        while let Some(c) = self.rest.chars().next() {
            if inside {
                if c == '"' && !escaped {
                    inside = false;
                }
                escaped = c == '\\' && !escaped;
            } else if c.is_whitespace() {
                self.rest = self.rest.trim_start();
                if depth == 0
                    && !value.ends_with(operators)
                    && !(self.rest.starts_with(operators)
                        && self.rest[1..].starts_with(char::is_whitespace))
                {
                    break;
                }
                continue;
            } else {
                match c {
                    ',' if depth == 0 => break,
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth = depth.saturating_sub(1),
                    '"' => inside = true,
                    _ => {}
                }
            }
            value.push(c);
            self.rest = &self.rest[c.len_utf8()..];
        }
        Some(value)
    }

    fn quoted(&mut self) -> Option<String> {
        self.rest = &self.rest[1..];
        let mut out = String::new();
        let mut chars = self.rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    out.push(c);
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                }
                '"' if chars.as_str().starts_with('"') => {
                    chars.next();
                    out.push(c);
                }
                '"' => {
                    self.rest = chars.as_str();
                    return Some(out);
                }
                _ => out.push(c),
            }
        }
        self.error("unterminated quoted macro argument");
        None
    }
}

/// Append a GNU expansion. The global invocation number and the instance
/// number in this particular macro both start at zero.
pub(crate) fn expand(
    out: &mut String,
    body: &str,
    bindings: &[(String, String)],
    global: u64,
    instance: u64,
) -> Result<(), String> {
    use std::fmt::Write;

    let mut rest = body;
    while let Some(i) = rest.find(['\\', '&']) {
        out.push_str(&rest[..i]);
        let sigil = rest.as_bytes()[i] as char;
        rest = &rest[i + 1..];
        if sigil == '\\' {
            if let Some(tail) = rest.strip_prefix('@') {
                write!(out, "{global}").unwrap();
                rest = tail;
                continue;
            }
            if let Some(tail) = rest.strip_prefix('+') {
                write!(out, "{instance}").unwrap();
                rest = tail;
                continue;
            }
            if let Some(tail) = rest.strip_prefix('(') {
                let Some((literal, tail)) = tail.split_once(')') else {
                    return Err("missing `)` after `\\(` in macro body".into());
                };
                out.push_str(literal);
                rest = tail;
                continue;
            }
            if let Some(tail) = rest.strip_prefix('\\') {
                out.push('\\');
                rest = tail;
                continue;
            }
        }
        // Whitespace can be introduced by a C preprocessor between the
        // backslash and the formal name. Keep unknown escapes untouched.
        let text = if sigil == '\\' {
            rest.trim_start_matches([' ', '\t'])
        } else {
            rest
        };
        let (name, tail) = split_name(text);
        if !name.is_empty()
            && let Some((_, value)) = bindings.iter().find(|(param, _)| param == name)
        {
            out.push_str(value);
            let terminator = if sigil == '&' { '&' } else { '\'' };
            rest = tail.strip_prefix(terminator).unwrap_or(tail);
        } else {
            out.push(sigil);
        }
    }
    out.push_str(rest);
    Ok(())
}
