//! DEC PDP-11 MACRO-11 Language Reference Manual, AA-KX10A-TC (May 1988).
//! Chapters 2 and 3. A quote in an operand takes one or two characters
//! without a closing quote. In a string directive almost any printing
//! character can be a delimiter. Read the operation before lexing its
//! operand field, retaining the original source positions in either case.

use crate::assembler::{Assembler, Reader};
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind, Token};
use crate::parser::{Body, LabelDef, Statement};
use crate::source::Span;
use crate::symbol::Binding;
use std::collections::HashMap;

mod condition;
mod data;
mod float;
mod macros;
mod sections;
use data::{rad50_code, rad50_word};

#[derive(Default)]
pub(crate) struct State {
    radix: Option<u32>,
    block: u32,
    lsb: bool,
    uppercase: bool,
    card: bool,
    lcm: bool,
    fpt: bool,
    disable_reg: bool,
    strict: Vec<std::ops::Range<usize>>,
    pub(crate) narg: Option<usize>,
    generated: u32,
    sections: sections::Sections,
    registers: HashMap<Name, u8>,
}

impl State {
    fn new_block(&mut self) {
        self.block += 1;
        self.generated = 0;
    }
}

#[derive(Clone, Copy)]
struct Line<'a> {
    rest: &'a str,
    pos: u32,
}

fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '$')
}

impl<'a> Line<'a> {
    fn take(&mut self, n: usize) -> &'a str {
        let (s, rest) = self.rest.split_at(n);
        self.pos += n as u32;
        self.rest = rest;
        s
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.rest.chars().next()?;
        self.take(ch.len_utf8());
        Some(ch)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.rest.starts_with(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn skip(&mut self) {
        self.take(self.rest.len() - self.rest.trim_start().len());
    }

    fn done(&self) -> bool {
        self.rest.is_empty() || self.rest.starts_with(';')
    }

    fn word(&mut self) -> &'a str {
        self.take(self.rest.find(|c| !name_char(c)).unwrap_or(self.rest.len()))
    }

    fn span(&self, start: u32) -> Span {
        Span::new(start, self.pos)
    }

    fn token(&self, start: u32, kind: TokKind, space: bool) -> Token {
        Token {
            kind,
            span: self.span(start),
            preceded_by_space: space,
        }
    }

    fn label(&mut self) -> Option<(&'a str, Span, bool)> {
        let mut next = *self;
        let word = next.word();
        let span = next.span(self.pos);
        next.skip();
        if word.is_empty() || !next.eat(':') {
            return None;
        }
        let global = next.eat(':');
        next.skip();
        *self = next;
        Some((word, span, global))
    }

    // §6.1.6. Content inside .REM can include apparent macro or
    // conditional terminators, so skip it even during block capture.
    fn remark(mut self, open: &mut Option<(char, Span)>) -> bool {
        if let Some((delim, _)) = *open {
            if self.rest.contains(delim) {
                *open = None;
            }
            return true;
        }
        self.skip();
        while self.label().is_some() {}
        let start = self.pos;
        if !self.word().eq_ignore_ascii_case(".rem") {
            return false;
        }
        self.skip();
        let Some(delim) = self.bump() else {
            return false;
        };
        if !self.rest.contains(delim) {
            *open = Some((delim, self.span(start)));
        }
        true
    }

    fn raw(&mut self, comments: bool) -> Vec<Token> {
        let start = self.pos;
        let text = if comments {
            self.rest.split(';').next().unwrap_or("")
        } else {
            self.rest
        }
        .trim_end();
        if text.is_empty() {
            return vec![];
        }
        self.take(text.len());
        // A macro header or invocation is read as text by the expander.
        vec![self.token(start, TokKind::Int(0), true)]
    }
}

impl Assembler {
    pub(crate) fn macro11_next(&mut self, reader: &mut Reader) -> Option<Statement> {
        let mut remark = None;
        loop {
            if self.diags.saturated() {
                return None;
            }
            let file = self.sm.file(reader.parser.file());
            let at = reader.parser.offset();
            let Some(raw) = file.src[at..].split_inclusive('\n').next() else {
                if let Some((_, span)) = remark {
                    self.diags.error(span, "unterminated .REM comment");
                }
                return None;
            };
            let base = file.start + at as u32;
            reader.parser.set_offset(at + raw.len());
            let mut text = raw.trim_end_matches(['\r', '\n']).to_owned();
            if self.macro11.card
                && let Some((end, _)) = text.char_indices().nth(72)
            {
                text.truncate(end);
            }
            if self.macro11.uppercase {
                text.make_ascii_uppercase();
            }
            let mut line = Line {
                rest: &text,
                pos: base,
            };
            line.skip();
            if !line.remark(&mut remark)
                && !line.done()
                && let Some(stmt) = self.macro11_statement(line)
            {
                return Some(stmt);
            }
        }
    }

    // Capture unexpanded text without interpreting macro parameters as
    // operands or allowing labels in a definition to change the caller's scope.
    pub(crate) fn macro11_capture(
        &mut self,
        reader: &mut Reader,
        opens: &[&str],
        closes: &[&str],
        span: Span,
    ) -> Option<String> {
        let file = self.sm.file(reader.parser.file());
        let start = reader.parser.offset();
        let mut depth = 1;
        let mut remark = None;
        for raw in file.src[start..].split_inclusive('\n') {
            let at = reader.parser.offset();
            reader.parser.set_offset(at + raw.len());
            let mut line = Line { rest: raw, pos: 0 };
            if line.remark(&mut remark) {
                continue;
            }
            line.skip();
            while line.label().is_some() {}
            let word = line.word();
            if opens.iter().any(|d| word.eq_ignore_ascii_case(d)) {
                depth += 1;
            } else if closes.iter().any(|d| word.eq_ignore_ascii_case(d)) {
                depth -= 1;
                if depth == 0 {
                    return Some(file.src[start..at].to_owned());
                }
            }
        }
        self.diags.error(
            span,
            format!("unterminated MACRO-11 block, expected {}", closes[0]),
        );
        None
    }

    fn macro11_symbol(&mut self, word: &str, span: Span) -> Name {
        if word.starts_with(|c: char| c.is_ascii_digit()) {
            if let Some(n @ 1..) = word.strip_suffix('$').and_then(|n| n.parse::<u16>().ok()) {
                return self
                    .interner
                    .intern(&format!(".L\0macro11.{}.{n}$", self.macro11.block));
            }
            self.diags
                .error(span, "expected a local symbol from 1$ to 65535$");
        }
        // A MACRO-11 symbol consists of ASCII name characters. Only the
        // first six are significant, even in a longer spelling (§3.2).
        self.interner
            .intern(&word[..word.len().min(6)].to_ascii_uppercase())
    }

    fn macro11_statement(&mut self, mut line: Line<'_>) -> Option<Statement> {
        let start = line.pos;
        let mut labels = vec![];
        let active = self.cond_active();
        loop {
            while let Some((word, span, global)) = line.label() {
                if !active {
                    continue;
                }
                let local = word.as_bytes()[0].is_ascii_digit();
                if !self.macro11.disable_reg
                    && default_register(&word.to_ascii_uppercase()).is_some()
                {
                    self.diags
                        .error(span, "cannot redefine a default PDP-11 register as a label");
                    continue;
                }
                if !local && !self.macro11.lsb {
                    self.macro11.new_block();
                }
                let name = self.macro11_symbol(word, span);
                if global {
                    if local {
                        self.diags.error(span, "a local symbol cannot be global");
                    }
                    let id = self.symbols.intern(name, span);
                    self.symbols.get_mut(id).binding = Binding::Global;
                }
                labels.push(LabelDef::Named(name, span));
            }
            let mut test = line;
            if !active || !test.word().eq_ignore_ascii_case(".iif") {
                break;
            }
            if !self.macro11_condition(&mut test, true) {
                line.rest = "";
                break;
            }
            line = test;
        }
        let head = line;
        let word = line.word();
        let span = line.span(head.pos);
        let mut op = word.to_ascii_lowercase();
        line.skip();
        let mut raw = false;
        let body = if !active
            && !matches!(
                op.as_str(),
                ".if" | ".endc" | ".endif" | ".else" | ".iff" | ".ift" | ".iftf"
            ) {
            return None;
        } else if head.done() {
            None
        } else if !word.is_empty() && line.eat('=') {
            if word == "." {
                Some(Body::SetLocation { span })
            } else {
                let name = self.macro11_symbol(word, span);
                if line.eat('=') {
                    let id = self.symbols.intern(name, span);
                    self.symbols.get_mut(id).binding = Binding::Global;
                }
                line.eat(':');
                Some(Body::Assign {
                    name,
                    span: line.span(span.lo),
                })
            }
        } else {
            // A number or a list of expressions in the operation field
            // implies .WORD (§6.3.2). A mnemonic takes precedence over a
            // symbol when the token is a complete operation field.
            let bare_symbol = line.done()
                && !word.is_empty()
                && self
                    .interner
                    .lookup(&word[..word.len().min(6)].to_ascii_uppercase())
                    .is_some_and(|n| self.symbols.lookup(n).is_some())
                && !self
                    .interner
                    .lookup(&op)
                    .is_some_and(|n| self.macros.contains_key(&n));
            if word.is_empty()
                || bare_symbol
                || word == "."
                || word.as_bytes()[0].is_ascii_digit()
                || (!word.starts_with('.') && line.rest.starts_with(','))
                || (!word.starts_with('.')
                    && line.pos == span.hi
                    && line.rest.starts_with(['+', '-', '*', '/', '&', '!']))
            {
                line = head;
                op = ".word".into();
            }
            if op == ".endc" {
                op = ".endif".into();
            }
            if op == ".mexit" {
                op = ".exitm".into();
            }
            let short = &op[..op.len().min(6)];
            let name = if let Some(n) = self.interner.lookup(short)
                && self.macros.contains_key(&n)
            {
                n
            } else {
                self.interner.intern(&op)
            };
            raw = matches!(op.as_str(), ".macro" | ".endm" | ".irp" | ".irpc")
                || self.macros.contains_key(&name);
            if op.starts_with('.') && !self.macros.contains_key(&name) {
                Some(Body::Directive { name, span })
            } else {
                Some(Body::Insn {
                    mnemonic: name,
                    span,
                })
            }
        };
        let mut toks = match op.as_str() {
            _ if !active => vec![],
            _ if raw => line.raw(false),
            ".if" => {
                let start = line.pos;
                let condition = self.macro11_condition(&mut line, false);
                vec![line.token(start, TokKind::Int(u64::from(condition)), true)]
            }
            ".title" | ".sbttl" | ".ident" | ".list" | ".nlist" | ".page" | ".cross"
            | ".nocross" => vec![],
            ".ascii" | ".asciz" | ".rad50" => self.macro11_strings(&mut line)?,
            ".include" => {
                let start = line.pos;
                let s = line.delimited().or_else(|| {
                    self.diags
                        .error(line.span(start), "expected a delimited include file name");
                    None
                })?;
                line.skip();
                if !line.done() {
                    self.diags
                        .error(line.span(start), "trailing text after include file name");
                }
                vec![line.token(
                    start,
                    TokKind::Str(self.pool.add(s.as_bytes().to_vec())),
                    true,
                )]
            }
            ".nchr" => self.macro11_nchr(&mut line)?,
            ".packed" | ".radix" | ".flt2" | ".flt4" => line.raw(true),
            _ => self.macro11_operands(&mut line, &op)?,
        };
        if matches!(op.as_str(), ".error" | ".print") {
            line.take(line.rest.len());
        }
        if matches!(op.as_str(), ".globl" | ".weak" | ".enabl" | ".dsabl") {
            let mut list = Vec::with_capacity(toks.len());
            let mut after_name = false;
            for t in toks {
                let name = t.ident().is_some();
                if name && after_name {
                    list.push(Token {
                        kind: TokKind::Punct(Punct::Comma),
                        ..t
                    });
                }
                list.push(t);
                after_name = name;
            }
            toks = list;
        }
        if !raw && let Some(ref b) = body {
            self.macro11_registers(b, &mut toks)?;
            if let Body::Assign { name, .. } = b
                && self
                    .symbols
                    .lookup(*name)
                    .is_some_and(|id| self.symbols.get(id).binding == Binding::Global)
            {
                for tok in &toks {
                    if let Some(n) = tok.ident()
                        && !self
                            .symbols
                            .lookup(n)
                            .is_some_and(|id| self.symbols.get(id).is_defined())
                    {
                        self.diags.error(
                            tok.span,
                            "forward reference in a global MACRO-11 assignment",
                        );
                    }
                }
            }
            if matches!(b, Body::Insn { .. })
                || matches!(
                    op.as_str(),
                    ".word" | ".blkw" | ".rad50" | ".flt2" | ".flt4" | ".limit"
                )
            {
                self.macro11_mark_word(span);
            }
        }
        Some(Statement {
            labels,
            body,
            symbol: None,
            toks,
            args: 0,
            span: line.span(start),
        })
    }

    // DEC §3.4 allows absolute expressions after % and assignments
    // such as INDEX=%2. Collapse each such operand into a single register
    // before the PDP-11 encoder recognizes (Rn)+, -(Rn) and n(Rn).
    fn macro11_registers(&mut self, body: &Body, toks: &mut Vec<Token>) -> Option<()> {
        let op = if let Body::Directive { name, .. } = body {
            self.interner.get(*name)
        } else {
            ""
        };
        let instruction = matches!(body, Body::Insn { .. }) || op == ".ntype";
        if !matches!(
            op,
            "" | ".ntype" | ".word" | ".byte" | ".blkb" | ".blkw" | ".rept" | ".error" | ".print"
        ) {
            return Some(());
        }
        let ntype = op == ".ntype";
        let mut alias = None;
        let mut i = usize::from(ntype);
        while i < toks.len() {
            let tok = toks[i];
            let n = if tok.is_punct(Punct::Percent) {
                let mut cur = Cursor::new(&toks[i + 1..]);
                let e = self.parse_expr(&mut cur)?;
                let n = self.eval_absolute(e, "a register number")?;
                if !(0..=7).contains(&n) {
                    self.diags
                        .error(tok.span, "expected a PDP-11 register from %0 to %7");
                    return None;
                }
                let end = i + cur.pos();
                toks[i].span.hi = toks[end].span.hi;
                toks.drain(i + 1..=end);
                Some(n as u8)
            } else {
                tok.ident().and_then(|name| {
                    if !self.macro11.disable_reg
                        && let Some(n) = default_register(self.interner.get(name))
                    {
                        Some(n)
                    } else {
                        self.macro11.registers.get(&name).copied()
                    }
                })
            };
            if let Some(n) = n {
                if toks.len() == 1 {
                    alias = Some(n);
                }
                toks[i].kind = if instruction && (i == 0 || !toks[i - 1].is_punct(Punct::Hash)) {
                    // The encoder must distinguish a disabled register name
                    // used as a symbol from an explicit %n.
                    TokKind::Ident(self.interner.intern(&format!("%{n}")))
                } else {
                    TokKind::Int(u64::from(n))
                };
            }
            i += 1;
        }
        if let Body::Assign { name, span } = body {
            if !self.macro11.disable_reg && default_register(self.interner.get(*name)).is_some() {
                self.diags
                    .error(*span, "cannot redefine a default PDP-11 register");
                return None;
            }
            if let Some(n) = alias {
                self.macro11.registers.insert(*name, n);
            } else {
                self.macro11.registers.remove(name);
            }
        }
        Some(())
    }

    fn macro11_tokens(
        &mut self,
        line: &mut Line<'_>,
        data: bool,
        embedded: bool,
    ) -> Option<Vec<Token>> {
        let mut radix = self.macro11.radix.unwrap_or(8);
        let mut temporary = None;
        let mut groups = vec![];
        let mut toks = Vec::new();
        let mut empty = true;
        loop {
            let before = line.pos;
            line.skip();
            let start = line.pos;
            if data && empty && (line.done() || line.rest.starts_with(',')) {
                toks.push(line.token(start, TokKind::Int(0), false));
            }
            if line.done() {
                break;
            }
            if embedded && groups.is_empty() && line.eat('>') {
                return Some(toks);
            }
            let input = line.rest;
            let c = line.bump()?;
            let kind = match c {
                '^' => {
                    let code = line.bump().unwrap_or_default().to_ascii_uppercase();
                    match code {
                        'C' => TokKind::Punct(Punct::Tilde),
                        'F' => self.macro11_float_word(line)?,
                        'R' => {
                            let mut codes = Vec::with_capacity(3);
                            for b in line.word().bytes().take(3) {
                                codes.push(rad50_code(b)?);
                            }
                            TokKind::Int(u64::from(rad50_word(&codes)))
                        }
                        'D' | 'B' | 'O' | 'X' => {
                            temporary = Some(match code {
                                'D' => 10,
                                'B' => 2,
                                'O' => 8,
                                _ => 16,
                            });
                            continue;
                        }
                        _ => {
                            self.diags
                                .error(line.span(start), "unknown MACRO-11 unary operator");
                            return None;
                        }
                    }
                }
                '\'' | '"' => {
                    let mut value = 0;
                    for i in 0..if c == '"' { 2 } else { 1 } {
                        let Some(ch @ (' '..='~' | '\t')) = line.bump() else {
                            self.diags
                                .error(line.span(start), "expected ASCII character after quote");
                            return None;
                        };
                        value |= (ch as u64) << (8 * i);
                    }
                    TokKind::Int(value)
                }
                '%' => TokKind::Punct(Punct::Percent),
                c if name_char(c) => {
                    line.word();
                    let word = &input[..input.len() - line.rest.len()];
                    if word == "." {
                        TokKind::Punct(Punct::Dot)
                    } else if c.is_ascii_digit() && !word.ends_with('$') {
                        let (digits, base) = if let Some(n) = word.strip_suffix('.') {
                            (n, 10)
                        } else {
                            (word, temporary.unwrap_or(radix))
                        };
                        let Ok(value) = u16::from_str_radix(digits, base) else {
                            self.diags.error(
                                line.span(start),
                                format!("invalid 16-bit base-{base} number {word}"),
                            );
                            return None;
                        };
                        TokKind::Int(u64::from(value))
                    } else {
                        TokKind::Ident(self.macro11_symbol(word, line.span(start)))
                    }
                }
                '<' | '(' => {
                    groups.push((c, radix));
                    radix = temporary.unwrap_or(radix);
                    TokKind::Punct(Punct::LParen)
                }
                '>' | ')' => {
                    if let Some((open, old)) = groups.pop()
                        && (c == '>') == (open == '<')
                    {
                        radix = old;
                    } else {
                        self.diags
                            .error(line.span(start), "unmatched closing delimiter");
                        return None;
                    }
                    TokKind::Punct(Punct::RParen)
                }
                _ => TokKind::Punct(match c {
                    '+' => Punct::Plus,
                    '-' => Punct::Minus,
                    '*' => Punct::Star,
                    '/' => Punct::Slash,
                    '&' => Punct::Amp,
                    '!' => Punct::Pipe,
                    '#' => Punct::Hash,
                    '@' => Punct::At,
                    ',' => Punct::Comma,
                    _ => {
                        self.diags.error(
                            line.span(start),
                            format!("unexpected character {c:?} in MACRO-11 operand"),
                        );
                        return None;
                    }
                }),
            };
            if !matches!(c, '+' | '-') && kind != TokKind::Punct(Punct::Tilde) {
                temporary = None;
            }
            empty = c == ',';
            toks.push(line.token(start, kind, start != before));
        }
        if embedded || !groups.is_empty() || temporary.is_some() {
            self.diags.error(
                Span::new(line.pos, line.pos),
                "incomplete MACRO-11 expression",
            );
            return None;
        }
        Some(toks)
    }
}

fn default_register(name: &str) -> Option<u8> {
    match name.as_bytes() {
        b"SP" => Some(6),
        b"PC" => Some(7),
        [b'R', n @ b'0'..=b'7'] => Some(n - b'0'),
        _ => None,
    }
}
