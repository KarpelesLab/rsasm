//! Microchip AVR Assembler (AVRASM2). See the AVR Assembler manual,
//! sections 3, 5 and 7. Unlike relocatable GNU source, this assembler uses
//! three absolute location counters. Only instruction operands naming branch
//! targets convert the program word address back to the encoder's bytes.

use super::{AvrFlag, isa, operand};
use crate::arch::TargetFlag;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::diag::DiagBag;
use crate::expr::{BinOp, ExprKind, ExprParser, ExprRef, UnOp};
use crate::intern::{Interner, Name};
use crate::lexer::{Punct, TokKind, Token};
use crate::parser::{Body, Statement};
use crate::section::{FragKind, Fragment, SectionFlags, SectionKind};
use crate::source::Span;
use crate::symbol::SymbolValue;
use std::collections::HashMap;

#[derive(Copy, Clone, Default, PartialEq, Eq)]
enum Segment {
    #[default]
    Code,
    Data,
    Eeprom,
}

#[derive(Default)]
pub(crate) struct State {
    segment: Segment,
    code: u64,
    data: Option<u64>,
    eeprom: u64,
    aliases: HashMap<Name, Name>,
    defines: HashMap<Name, Vec<Token>>,
}

impl State {
    pub(crate) fn pc(&self) -> u64 {
        match self.segment {
            Segment::Code => self.code,
            Segment::Data => self.data.unwrap_or(0),
            Segment::Eeprom => self.eeprom,
        }
    }
}

/// Symbol lookup is case insensitive. Keep strings, include names, and the
/// original source spans intact. Translate the common preprocessor directives
/// before the statement parser looks for a leading directive.
pub(crate) fn normalize(toks: &mut Vec<Token>, interner: &mut Interner) {
    if let [hash, word, ..] = &mut toks[..]
        && hash.is_punct(Punct::Hash)
        && let Some(n) = word.ident()
    {
        let text = match interner.get(n) {
            "undef" => ".undefine".to_owned(),
            "define" => ".pp_define".to_owned(),
            other => format!(".{other}"),
        };
        word.kind = TokKind::Ident(interner.intern(&text));
        word.span = hash.span.to(word.span);
        toks.remove(0);
    }
    for t in toks {
        if let Some(n) = t.ident() {
            let name = interner.get(n).to_ascii_lowercase();
            t.kind =
                TokKind::Ident(interner.intern(if name == ".elif" { ".elseif" } else { &name }));
        }
    }
}

/// Positional `@0` through `@9` arguments. Substitution never rescans
/// argument text, and an example in a comment is not a required argument.
pub(crate) fn expand_macro(
    body: &str,
    args: &str,
    span: Span,
    diags: &mut DiagBag,
) -> Option<String> {
    let args = crate::macros::split_args(args);
    if args.len() > 10 {
        diags.error(span, "an AVRASM2 macro takes at most ten arguments");
        return None;
    }
    let mut text = String::new();
    let mut chars = body.chars().peekable();
    let mut quote = None;
    let mut line = false;
    let mut block = false;
    while let Some(c) = chars.next() {
        if line {
            line = c != '\n';
        } else if block {
            if c == '*' && chars.peek() == Some(&'/') {
                text.push(c);
                text.push(chars.next()?);
                block = false;
                continue;
            }
        } else if let Some(q) = quote {
            if c == '\\' {
                text.push(c);
                if let Some(next) = chars.next() {
                    text.push(next);
                }
                continue;
            }
            if c == q {
                quote = None;
            }
        } else if matches!(c, '\'' | '"') {
            quote = Some(c);
        } else if c == ';' || (c == '/' && chars.peek() == Some(&'/')) {
            line = true;
        } else if c == '/' && chars.peek() == Some(&'*') {
            block = true;
        } else if c == '@'
            && let Some(digit) = chars.peek().and_then(|d| d.to_digit(10))
        {
            chars.next();
            let Some(arg) = args.get(digit as usize) else {
                diags.error(span, format!("missing macro argument `@{digit}`"));
                return None;
            };
            text.push_str(arg);
            continue;
        }
        text.push(c);
    }
    Some(text)
}

/// Build expression nodes so that a byte selector around a forward label is
/// evaluated with the final label value.
pub(crate) fn function(
    p: &mut ExprParser<'_>,
    name: Name,
    inner: ExprRef,
    span: Span,
) -> Option<ExprRef> {
    let name = p.interner.get(name);
    let op = match name {
        "low" => UnOp::Low,
        "high" | "byte2" => UnOp::High,
        "byte3" => UnOp::Bank,
        "lwrd" => UnOp::LowW,
        "hwrd" => UnOp::HighW,
        "abs" => UnOp::Abs,
        "log2" => UnOp::Log2,
        "int" => return Some(inner),
        "byte4" | "page" => {
            let (shift, mask) = if name == "page" {
                (16, 0x3f)
            } else {
                (24, 0xff)
            };
            let n = p.arena.int(shift, span);
            let high = p.arena.alloc(ExprKind::Binary(BinOp::Shr, inner, n), span);
            let mask = p.arena.int(mask, span);
            return Some(
                p.arena
                    .alloc(ExprKind::Binary(BinOp::And, high, mask), span),
            );
        }
        "exp2" => {
            let one = p.arena.int(1, span);
            return Some(
                p.arena
                    .alloc(ExprKind::Binary(BinOp::Shl, one, inner), span),
            );
        }
        _ => {
            p.diags
                .error(span, format!("unknown AVRASM2 function `{name}`"));
            return None;
        }
    };
    Some(p.arena.alloc(ExprKind::Unary(op, inner), span))
}

impl Assembler {
    pub(crate) fn avrasm_init(&mut self) {
        // Absolute word addresses cannot survive linker relaxation.
        self.arch.select_flag(
            &mut self.arch_state,
            TargetFlag::Avr(AvrFlag::LinkRelax(false)),
        );
        if !self.options.relocatable {
            let base = self.options.base_addr;
            if base & 1 != 0 {
                self.diags.error(
                    Span::DUMMY,
                    "AVR program memory must start at an even byte address",
                );
            }
            self.avrasm.code = base / 2;
            if base != 0 {
                self.cur_section().origin = Some(base);
            }
        }
    }

    pub(crate) fn avrasm_process(&mut self, stmt: &Statement) {
        let active = self.cond_active();
        let directive = match stmt.body {
            Some(Body::Directive { name, .. }) => self.interner.get(name).to_string(),
            _ => String::new(),
        };
        if !active
            && !matches!(
                directive.as_str(),
                ".if" | ".ifdef" | ".ifndef" | ".else" | ".elseif" | ".endif"
            )
        {
            return;
        }
        if active {
            for label in &stmt.labels {
                self.define_label(label);
            }
        }
        let span = stmt.span;
        let mark = self.exprs.len();
        let src = stmt.arg_cursor();
        let args = src.rest();
        if matches!(directive.as_str(), ".pp_define" | ".undefine") {
            self.avrasm_define(args, directive == ".undefine", span);
            return;
        }
        if directive == ".include"
            && let [open, inner @ .., close] = args
            && open.is_punct(Punct::Lt)
            && close.is_punct(Punct::Gt)
            && !inner.is_empty()
        {
            let name = self.sm.span_text(Cursor::new(inner).remaining_span());
            if let Some(path) = self.find_include(name) {
                self.include(&path, span);
            } else {
                self.diags
                    .error(span, format!("cannot find include file `{name}`"));
            }
            return;
        }
        let mut args = if matches!(directive.as_str(), ".ifdef" | ".ifndef")
            || (!active && directive != ".elseif")
        {
            args.to_vec()
        } else {
            let mut expanded = Vec::new();
            if !self.avrasm_expand(args, &mut expanded, 0) {
                return;
            }
            self.avrasm_operands(&expanded, &directive)
        };
        let mut cur = Cursor::new(&args);
        match stmt.body {
            None => (),
            Some(Body::Insn { mnemonic, span: ms }) => {
                if self.avrasm.segment != Segment::Code {
                    self.diags
                        .error(span, "instructions require a code segment (`.cseg`)");
                    return;
                }
                if self.interner.get(mnemonic) == "__gcc_isr" {
                    self.diags
                        .error(span, "`__gcc_isr` requires the GNU AVR dialect");
                    return;
                }
                let start = self.cur_section().frags.len();
                self.instruction_tokens(&args, mnemonic, ms, span);
                let bytes: u64 = self.cur_section().frags[start..]
                    .iter()
                    .map(Fragment::size)
                    .sum();
                self.avrasm.code += bytes / 2;
                self.avrasm_check_flash(span);
            }
            Some(Body::Directive { name, .. }) => {
                match directive.as_str() {
                    ".cseg" | ".dseg" | ".eseg" => self.avrasm_segment(&directive),
                    ".device" => self.avrasm_device(&mut cur, span),
                    ".org" => self.avrasm_origin(&mut cur, span),
                    ".db" | ".dw" | ".dd" | ".dq" => self.avrasm_data(&mut cur, &directive, span),
                    ".byte" => self.avrasm_reserve(&mut cur, span),
                    ".equ" | ".set" | ".define" | ".def" | ".undef" => {
                        self.avrasm_symbol(&mut cur, &directive, span)
                    }
                    ".pragma" | ".list" | ".nolist" | ".listmac" | ".nolistmac" => return,
                    ".exit" | ".end" => self.end_of_source = true,
                    ".message" => {
                        if let TokKind::Str(index) = cur.advance().kind {
                            let text = String::from_utf8_lossy(self.pool.get(index));
                            self.diags.emit(crate::diag::Diagnostic::new(
                                crate::diag::Severity::Note,
                                span,
                                text,
                            ));
                        } else {
                            self.diags.error(span, "`.message` expects a quoted string");
                        }
                    }
                    ".if" | ".ifdef" | ".ifndef" | ".elseif" | ".else" | ".endif" | ".include"
                    | ".error" | ".warning" => {
                        let mut statement = stmt.clone();
                        let name = if matches!(directive.as_str(), ".ifdef" | ".ifndef")
                            && let [token] = args.as_mut_slice()
                            && let Some(sym) = token.ident()
                        {
                            token.kind = TokKind::Int(u64::from(
                                self.avrasm_defined(sym) == (directive == ".ifdef"),
                            ));
                            self.interner.intern(".if")
                        } else {
                            name
                        };
                        statement.toks = args;
                        statement.args = 0;
                        self.builtin_directive(&statement, name);
                        return;
                    }
                    _ => {
                        self.diags
                            .error(span, format!("unknown AVRASM2 directive `{directive}`"));
                        return;
                    }
                }
                self.expect_end(&mut cur);
            }
            Some(Body::Assign { name, span }) => {
                if let Some(e) = self.parse_expr(&mut cur) {
                    self.bind_set_values(mark);
                    self.set_symbol(name, e, span);
                    self.expect_end(&mut cur);
                }
            }
            _ => self
                .diags
                .error(span, "expected an AVRASM2 instruction, label or directive"),
        }
        self.bind_set_values(mark);
        self.bind_positional(mark);
    }

    fn avrasm_defined(&self, name: Name) -> bool {
        self.avrasm.aliases.contains_key(&name)
            || self.avrasm.defines.contains_key(&name)
            || self
                .symbols
                .lookup(name)
                .is_some_and(|id| self.symbols.get(id).is_defined())
    }

    // Source-level #defines substitute tokens, preserving grouping exactly
    // as written. A guard without a value counts as true.
    fn avrasm_define(&mut self, args: &[Token], remove: bool, span: Span) {
        let mut cur = Cursor::new(args);
        let Some((name, _)) = self.expect_name(&mut cur) else {
            return;
        };
        if remove {
            self.avrasm.defines.remove(&name);
            self.expect_end(&mut cur);
            return;
        }
        if cur.check_punct(Punct::LParen) && !cur.peek().preceded_by_space {
            self.diags.error(
                span,
                "function-like #defines are unsupported. Use `.macro` with positional arguments",
            );
            return;
        }
        let mut body = cur.rest().to_vec();
        if body.is_empty() {
            body.push(Token {
                kind: TokKind::Int(1),
                span,
                preceded_by_space: true,
            });
        }
        self.avrasm.defines.insert(name, body);
    }

    fn avrasm_expand(&mut self, args: &[Token], out: &mut Vec<Token>, depth: u32) -> bool {
        let mut cur = Cursor::new(args);
        while !cur.at_end() {
            let t = cur.advance();
            if depth >= 64 || out.len() >= 65536 {
                self.diags
                    .error(t.span, "#define expansion too large or recursive");
                return false;
            }
            if let Some(n) = t.ident() {
                if self.interner.get(n) == "defined" {
                    out.push(t);
                    if cur.check_punct(Punct::LParen) {
                        out.push(cur.advance());
                    }
                    if !cur.at_end() {
                        out.push(cur.advance());
                    }
                    continue;
                }
                if let Some(mut body) = self.avrasm.defines.get(&n).cloned() {
                    for token in &mut body {
                        token.span = t.span;
                    }
                    if !self.avrasm_expand(&body, out, depth + 1) {
                        return false;
                    }
                    continue;
                }
            }
            out.push(t);
        }
        true
    }

    // Replace only operands. The first token in an assignment or register
    // definition names the binding itself, even when it already exists.
    fn avrasm_operands(&mut self, args: &[Token], directive: &str) -> Vec<Token> {
        let mut out = Vec::with_capacity(args.len());
        let mut cur = Cursor::new(args);
        if matches!(
            directive,
            ".equ" | ".set" | ".def" | ".undef" | ".define" | ".device" | ".ifdef" | ".ifndef"
        ) && !cur.at_end()
        {
            out.push(cur.advance());
        }
        // A data list evaluates PC at each element, in program words
        // for CSEG and bytes for ESEG.
        let width = match directive {
            ".db" => 1,
            ".dw" => 2,
            ".dd" => 4,
            ".dq" => 8,
            _ => 0,
        };
        let mut item = width;
        let mut offset = 0;
        let unit = if self.avrasm.segment == Segment::Code {
            2
        } else {
            1
        };
        while !cur.at_end() {
            let mut t = cur.advance();
            if t.is_punct(Punct::Comma) {
                offset += item;
                item = width;
            } else if width == 1
                && let TokKind::Str(index) = t.kind
            {
                item = self.pool.get(index).len() as u64;
            }
            if let Some(n) = t.ident() {
                match self.interner.get(n) {
                    "pc" => t.kind = TokKind::Int(self.avrasm.pc() + offset / unit),
                    "defined" => {
                        let parens = cur.eat_punct(Punct::LParen).is_some();
                        let Some((symbol, _)) = self.expect_name(&mut cur) else {
                            break;
                        };
                        if parens && cur.eat_punct(Punct::RParen).is_none() {
                            self.diags
                                .error(t.span, "expected `)` after DEFINED argument");
                        }
                        t.kind = TokKind::Int(u64::from(self.avrasm_defined(symbol)));
                    }
                    "strlen" => {
                        if cur.eat_punct(Punct::LParen).is_none() {
                            self.diags.error(t.span, "expected `(` after STRLEN");
                            break;
                        }
                        let TokKind::Str(index) = cur.advance().kind else {
                            self.diags.error(t.span, "STRLEN requires a string literal");
                            break;
                        };
                        t.kind = TokKind::Int(self.pool.get(index).len() as u64);
                        if cur.eat_punct(Punct::RParen).is_none() {
                            self.diags
                                .error(t.span, "expected `)` after STRLEN argument");
                        }
                    }
                    _ => {
                        if let Some(r) = self.avrasm.aliases.get(&n) {
                            t.kind = TokKind::Ident(*r)
                        }
                    }
                }
            }
            out.push(t);
        }
        out
    }

    fn avrasm_device(&mut self, cur: &mut Cursor<'_>, span: Span) {
        let Some((n, _)) = self.expect_name(cur) else {
            return;
        };
        let name = self.interner.get(n);
        match self.arch.selects_cpu(&mut self.arch_state, name, false) {
            Ok(true) => (),
            Ok(false) => self
                .diags
                .error(span, format!("unknown AVR device `{name}`")),
            Err(msg) => self.diags.error(span, msg),
        }
    }

    fn avrasm_symbol(&mut self, cur: &mut Cursor<'_>, dir: &str, span: Span) {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return;
        };
        if dir == ".undef" {
            if self.avrasm.aliases.remove(&name).is_none() {
                self.diags
                    .error(nspan, "expected a register alias defined by `.def`");
            }
            return;
        }
        let equals = cur.eat_punct(Punct::Eq).is_some();
        if !equals && dir != ".define" && !(dir == ".set" && cur.eat_punct(Punct::Comma).is_some())
        {
            self.diags.error(span, "expected `=` after the name");
            cur.set_pos(cur.all().len());
            return;
        }
        if dir == ".def" {
            let Some((reg, rs)) = self.expect_name(cur) else {
                return;
            };
            let tiny = isa::lookup(self.arch.name()).is_some_and(|m| m.mach == 100);
            if !operand::register_name(self.interner.get(reg), false)
                .is_some_and(|r| r <= 31 && (!tiny || r >= 16))
            {
                self.diags
                    .error(rs, "expected an AVR register available on this device");
            } else if self
                .symbols
                .lookup(name)
                .is_some_and(|id| self.symbols.get(id).is_defined())
            {
                self.diags
                    .error(nspan, "name is already defined as a symbol");
            } else {
                self.avrasm.aliases.insert(name, reg);
            }
            return;
        }
        let mark = self.exprs.len();
        let e = if dir == ".define" && cur.at_end() {
            self.exprs.int(1, span)
        } else if let Some(e) = self.parse_expr(cur) {
            e
        } else {
            return;
        };
        if self.avrasm.aliases.contains_key(&name) {
            self.diags.error(nspan, "name is already a register alias");
            return;
        }
        let id = self.symbols.intern(name, nspan);
        if !self.prepare_assignment(id, nspan, dir != ".set") {
            return;
        }
        self.bind_set_values(mark);
        let e = if dir == ".set" {
            let Some(value) = self.eval_absolute(e, "a `.set` value") else {
                return;
            };
            self.exprs.int(value as u64, span)
        } else {
            e
        };
        let sym = self.symbols.get_mut(id);
        sym.value = SymbolValue::Expr(e);
        sym.redefinable = dir == ".set";
        sym.def_span = nspan;
        self.symbols.mark_defined(id);
    }

    fn avrasm_segment(&mut self, dir: &str) {
        let id = match dir {
            ".cseg" => {
                self.avrasm.segment = Segment::Code;
                self.standard_section(".text")
            }
            ".dseg" => {
                if self.avrasm.data.is_none() {
                    // A device definition file may give the exact start of
                    // SRAM. The ordinary, reduced and extended I/O spaces
                    // have different ends.
                    let base = self
                        .interner
                        .lookup("sram_start")
                        .and_then(|name| self.symbols.lookup(name))
                        .and_then(|id| self.symbol_number(id))
                        .and_then(|n| u16::try_from(n).ok())
                        .unwrap_or_else(|| isa::memory(self.arch.name()).0);
                    self.avrasm.data = Some(base.into());
                }
                self.avrasm.segment = Segment::Data;
                self.standard_section(".bss")
            }
            _ => {
                self.avrasm.segment = Segment::Eeprom;
                let name = self.interner.intern(".eeprom");
                let mut flags = SectionFlags::data();
                flags.alloc = self.options.relocatable;
                self.get_or_create_section(name, SectionKind::Progbits, flags, 1)
            }
        };
        self.change_section(id);
    }

    fn avrasm_origin(&mut self, cur: &mut Cursor<'_>, span: Span) {
        let Some(expr) = self.parse_expr(cur) else {
            return;
        };
        let Some(pos) = self.eval_absolute(expr, "an AVRASM2 origin") else {
            return;
        };
        let code = self.avrasm.segment == Segment::Code;
        let limit = if code { 0x3fffff } else { 0xffffff };
        if !(0..=limit).contains(&pos) {
            self.diags
                .error(span, "origin outside the AVR address space");
            return;
        }
        let pos = pos as u64;
        if pos < self.avrasm.pc() && !self.cur_section().frags.is_empty() {
            self.diags
                .error(span, "cannot move the location counter backward");
            return;
        }
        match self.avrasm.segment {
            Segment::Code => {
                let e = self.exprs.int(pos * 2, span);
                self.origin(e, span);
                self.avrasm.code = pos;
            }
            Segment::Data => {
                let pad = pos.saturating_sub(self.avrasm.pc());
                if !self.cur_section().frags.is_empty() && pad > 0 {
                    self.avrasm_fill(pad, span);
                }
                self.avrasm.data = Some(pos);
            }
            Segment::Eeprom => {
                let e = self.exprs.int(pos, span);
                self.origin(e, span);
                self.avrasm.eeprom = pos;
            }
        }
    }

    fn avrasm_fill(&mut self, size: u64, span: Span) {
        self.cur_section().push(Fragment::new(
            FragKind::Fill {
                pattern: vec![0],
                size,
            },
            span,
        ));
    }

    fn avrasm_reserve(&mut self, cur: &mut Cursor<'_>, span: Span) {
        let Some(expr) = self.parse_expr(cur) else {
            return;
        };
        let Some(n) = self.eval_absolute(expr, "the `.byte` reservation size") else {
            return;
        };
        if self.avrasm.segment == Segment::Code {
            self.diags.error(
                span,
                "`.byte` reserves SRAM or EEPROM. Use `.db` to emit bytes",
            );
            return;
        }
        if n < 0 || n as u64 > 0x1000000u64.saturating_sub(self.avrasm.pc()) {
            self.diags
                .error(span, "reservation outside the AVR address space");
            return;
        }
        self.avrasm_fill(n as u64, span);
        let next = self.avrasm.pc() + n as u64;
        match self.avrasm.segment {
            Segment::Data => self.avrasm.data = Some(next),
            Segment::Eeprom => self.avrasm.eeprom = next,
            Segment::Code => unreachable!(),
        }
    }

    fn avrasm_check_flash(&mut self, span: Span) {
        if let Some(bytes) = isa::memory(self.arch.name()).1
            && self.avrasm.code > u64::from(bytes) / 2
        {
            self.diags.error(
                span,
                format!(
                    "program exceeds the {bytes} bytes of flash on {}",
                    self.arch.name()
                ),
            );
        }
    }

    fn avrasm_data(&mut self, cur: &mut Cursor<'_>, dir: &str, span: Span) {
        let width = match dir {
            ".db" => 1,
            ".dw" => 2,
            ".dd" => 4,
            _ => 8,
        };
        if self.avrasm.segment == Segment::Data {
            self.diags
                .error(span, "initialized data requires `.cseg` or `.eseg`");
            cur.set_pos(cur.all().len());
            return;
        }
        let mut size = 0usize;
        loop {
            if width == 1
                && let TokKind::Str(index) = cur.peek().kind
            {
                let data = self.pool.get(index).to_vec();
                self.emit_bytes(&data, cur.advance().span);
                size += data.len();
            } else {
                let Some(e) = self.parse_expr(cur) else {
                    return;
                };
                self.emit_value(width, e, self.exprs.span(e));
                size += usize::from(width);
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        if self.avrasm.segment == Segment::Code {
            // Padding belongs to this directive. Adjacent .db statements
            // never share a program word.
            if size % 2 == 1 {
                self.emit_bytes(&[0], span);
            }
            self.avrasm.code += size.div_ceil(2) as u64;
            self.avrasm_check_flash(span);
        } else {
            self.avrasm.eeprom += size as u64;
        }
    }
}
