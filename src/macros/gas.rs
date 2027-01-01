//! GNU as reads macro operands as text. In particular, a comma can mark an
//! omitted argument, and a quoted argument can hold an entire statement.

use super::{MacroDef, MacroParam};
use crate::assembler::Assembler;
use crate::lexer::{Punct, TokKind};
use crate::parser::Statement;
use std::borrow::Cow;

// Formal names, default values and LOCAL names live in the definition.
// Only arguments and generated names need new storage per invocation.
type Binding<'a> = (&'a str, Cow<'a, str>);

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

    pub(crate) fn bind<'d>(mut self, def: &'d MacroDef) -> Option<Vec<Binding<'d>>> {
        let mut bindings: Vec<_> = def
            .params
            .iter()
            .map(|p| (p.name.as_str(), Cow::Borrowed("")))
            .collect();
        let mut positional = 0;
        let mut named = false;
        while !self.rest.is_empty() {
            let (name, tail) = split_name(self.rest);
            let tail = tail.trim_start();
            if !self.asm.altmacro
                && !name.is_empty()
                && let Some(value) = tail.strip_prefix('=')
            {
                named = true;
                let Some(index) = def.params.iter().position(|p| p.name == name) else {
                    self.error(format!("unknown macro argument `{name}`"));
                    return None;
                };
                if !bindings[index].1.is_empty() {
                    self.asm.diags.warning(
                        self.stmt.span,
                        format!("macro argument `{name}` was already specified"),
                    );
                }
                self.rest = value.trim_start();
                bindings[index].1 = Cow::Owned(self.value()?);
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
                    bindings[positional].1 = Cow::Owned(self.rest.to_string());
                    break;
                }
                bindings[positional].1 = Cow::Owned(self.value()?);
                positional += 1;
            }
            self.eat(',');
        }
        for (p, (_, value)) in def.params.iter().zip(&mut bindings) {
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
                    *value = Cow::Borrowed(default);
                }
            }
        }
        Some(bindings)
    }

    /// .irp reads macro arguments. .irpc visits individual characters,
    /// preserving whitespace inside quotes. A missing list in either
    /// directive supplies one empty value.
    pub(crate) fn repeat(
        mut self,
        var: &str,
        body: &str,
        characters: bool,
        global: u64,
    ) -> Option<String> {
        let mut text = String::new();
        let mut bindings = [(var, Cow::Borrowed(""))];
        let mut quoted = false;
        let mut instance = 0;
        let empty = self.rest.is_empty();
        while !self.rest.is_empty() || (empty && instance == 0) {
            if !empty && characters {
                let c = self.rest.chars().next()?;
                self.rest = &self.rest[c.len_utf8()..];
                if c == '"' {
                    quoted = !quoted;
                    continue;
                }
                if !quoted && c.is_whitespace() {
                    continue;
                }
                let value = bindings[0].1.to_mut();
                value.clear();
                value.push(c);
            } else if !empty {
                bindings[0].1 = Cow::Owned(self.value()?);
                self.eat(',');
            }
            if let Err(msg) = expand(
                &mut text,
                body,
                &bindings,
                global,
                instance,
                self.asm.altmacro,
            ) {
                self.error(msg);
                return None;
            }
            text.push('\n');
            if !self.asm.sm.can_add(text.len()) {
                self.error("repeat expansion exceeds the source map size");
                return None;
            }
            instance += 1;
        }
        Some(text)
    }

    /// The argument text is always a suffix of the original statement.
    /// Reuse the assembler's tokens to evaluate % expressions with the
    /// current bindings, relocation rules and operator precedence.
    fn alternate_value(&mut self) -> Option<String> {
        let mut cur = self.stmt.arg_cursor();
        let start = self.stmt.span.hi - self.rest.len() as u32;
        cur.set_pos(cur.rest().partition_point(|t| t.span.lo < start));
        if cur.eat_punct(Punct::Percent).is_some() {
            let expr = self.asm.parse_expr(&mut cur)?;
            let value = self
                .asm
                .eval_absolute(expr, "alternate macro `%` argument")?;
            let end = cur.all()[cur.pos() - 1].span.hi;
            self.rest = &self.rest[(end - start) as usize..];
            return Some(value.to_string());
        }
        let quoted = !self.rest.starts_with('<');
        let mut value = String::new();
        if quoted {
            value.push('"');
        }
        loop {
            let token = cur.advance();
            let TokKind::Str(index) = token.kind else {
                self.error("unterminated alternate macro string");
                return None;
            };
            value.push_str(&String::from_utf8_lossy(self.asm.pool.get(index)));
            self.rest = &self.rest[(token.span.hi - token.span.lo) as usize..];
            if !self.rest.starts_with(['<', '\'', '"']) {
                break;
            }
        }
        if quoted {
            value.push('"');
        }
        Some(value)
    }

    fn value(&mut self) -> Option<String> {
        if self.asm.altmacro && self.rest.starts_with(['%', '<', '\'', '"']) {
            return self.alternate_value();
        }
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

/// LOCAL introduces substitutions for the remainder of one invocation.
/// Keep a line for each declaration so diagnostics retain their positions.
pub(crate) fn expand_macro<'a>(
    asm: &mut Assembler,
    def: &'a MacroDef,
    mut bindings: Vec<Binding<'a>>,
    global: u64,
) -> Result<String, String> {
    let mut out = String::with_capacity(def.body.len());
    if !asm.altmacro {
        expand(&mut out, &def.body, &bindings, global, def.instances, false)?;
        return Ok(out);
    }
    for line in def.body.split_inclusive('\n') {
        let (keyword, mut rest) = split_name(line.trim_start());
        if keyword.eq_ignore_ascii_case("local") && rest.starts_with(char::is_whitespace) {
            rest = rest.trim();
            while !rest.is_empty() && !rest.starts_with([';', '#']) && !rest.starts_with("//") {
                let (name, tail) = split_name(rest);
                if name.is_empty() {
                    return Err("expected a macro-local name".into());
                }
                if bindings.iter().any(|(n, _)| *n == name) {
                    return Err(format!("duplicate parameter or local name `{name}`"));
                }
                asm.gas_local_counter += 1;
                let prefix = if asm.options.format == crate::output::Format::Elf {
                    ".LL"
                } else {
                    "LL"
                };
                bindings.push((
                    name,
                    Cow::Owned(format!("{prefix}{:04x}", asm.gas_local_counter)),
                ));
                rest = tail.trim_start();
                rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
            }
            out.push('\n');
        } else {
            expand(&mut out, line, &bindings, global, def.instances, true)?;
        }
    }
    Ok(out)
}

/// Append a GNU expansion. The global invocation number and the instance
/// number in this particular macro both start at zero.
fn expand(
    out: &mut String,
    body: &str,
    bindings: &[Binding<'_>],
    global: u64,
    instance: u64,
    alternate: bool,
) -> Result<(), String> {
    use std::fmt::Write;

    let mut rest = body;
    let marker =
        |c: char| matches!(c, '\\' | '&') || (alternate && name_char(c) && !c.is_ascii_digit());
    while let Some(i) = rest.find(marker) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let sigil = rest.chars().next().unwrap();
        let bare = !matches!(sigil, '\\' | '&');
        if !bare {
            rest = &rest[1..];
        }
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
            && let Some((_, value)) = bindings.iter().find(|(param, _)| *param == name)
        {
            out.push_str(value);
            let terminator = if sigil == '&' || alternate { '&' } else { '\'' };
            rest = tail.strip_prefix(terminator).unwrap_or(tail);
        } else if bare {
            out.push_str(name);
            rest = tail;
        } else {
            out.push(sigil);
        }
    }
    out.push_str(rest);
    Ok(())
}

/// Only \+ and doubled backslashes are special in a counted .rept.
/// This lets \\+ survive as the counter of an inner repeat.
pub(crate) fn repeat_count(out: &mut String, mut body: &str, index: i64) {
    use std::fmt::Write;
    while let Some((before, tail)) = body.split_once('\\') {
        out.push_str(before);
        if let Some(rest) = tail.strip_prefix('+') {
            write!(out, "{index}").unwrap();
            body = rest;
        } else {
            out.push('\\');
            body = tail.strip_prefix('\\').unwrap_or(tail);
        }
    }
    out.push_str(body);
}
