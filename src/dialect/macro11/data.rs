//! MACRO-11 §§6.3–6.5. The numeric codes embedded in a string use
//! the current arithmetic radix, even for a .RAD50 string.
use super::*;
use crate::expr::{BinOp, ExprKind};
use crate::section::{FragKind, Fragment};

pub(super) fn rad50_code(b: u8) -> Option<u8> {
    Some(match b.to_ascii_uppercase() {
        b' ' => 0,
        c @ b'A'..=b'Z' => c - b'A' + 1,
        b'$' => 27,
        b'.' => 28,
        c @ b'0'..=b'9' => c - b'0' + 30,
        _ => return None,
    })
}

pub(super) fn rad50_word(codes: &[u8]) -> u16 {
    (0..3).fold(0, |word, i| {
        word * 40 + u16::from(codes.get(i).copied().unwrap_or(0))
    })
}

impl<'a> Line<'a> {
    pub(super) fn delimited(&mut self) -> Option<&'a str> {
        let delim = self.bump()?;
        if !delim.is_ascii_graphic() || matches!(delim, ':' | '<') {
            return None;
        }
        let text = self.take(self.rest.find(delim)?);
        self.bump();
        Some(text)
    }
}

impl Assembler {
    pub(super) fn macro11_strings(&mut self, line: &mut Line<'_>) -> Option<Vec<Token>> {
        let mut toks = vec![];
        loop {
            line.skip();
            let start = line.pos;
            if line.rest.is_empty() || (!toks.is_empty() && line.done()) {
                break;
            }
            if line.eat('<') {
                toks.push(line.token(start, TokKind::Punct(Punct::LParen), false));
                toks.extend(self.macro11_tokens(line, false, true)?);
                toks.push(line.token(line.pos - 1, TokKind::Punct(Punct::RParen), false));
            } else if let Some(s) = line.delimited() {
                toks.push(line.token(
                    start,
                    TokKind::Str(self.pool.add(s.as_bytes().to_vec())),
                    true,
                ));
            } else {
                self.diags.error(
                    line.span(start),
                    "expected a MACRO-11 string with matching delimiters",
                );
                return None;
            }
        }
        Some(toks)
    }

    fn macro11_text_data(&mut self, stmt: &Statement, op: &str) {
        let mut cur = stmt.arg_cursor();
        let mut bytes = Vec::new();
        let rad50 = op == ".rad50";
        while !cur.at_end() {
            let tok = cur.peek();
            if let TokKind::Str(i) = tok.kind {
                cur.advance();
                let s = self.pool.get(i);
                if rad50 {
                    for &b in s {
                        let Some(code) = rad50_code(b) else {
                            self.diags
                                .error(tok.span, "invalid character in RAD50 string");
                            return;
                        };
                        bytes.push(code);
                    }
                } else {
                    bytes.extend_from_slice(s);
                }
            } else {
                let Some(e) = self.parse_expr(&mut cur) else {
                    return;
                };
                let Some(n) = self.eval_absolute(e, "an embedded character code") else {
                    return;
                };
                let max = if rad50 { 39 } else { 255 };
                if !(0..=max).contains(&n) {
                    self.diags
                        .error(tok.span, format!("character code must be in 0..={max}"));
                    return;
                }
                bytes.push(n as u8);
            }
        }
        if rad50 {
            let packed: Vec<_> = bytes
                .chunks(3)
                .flat_map(|cs| rad50_word(cs).to_le_bytes())
                .collect();
            self.emit_bytes(&packed, stmt.span);
        } else {
            if op == ".asciz" {
                bytes.push(0);
            }
            self.emit_bytes(&bytes, stmt.span);
        }
    }

    fn macro11_packed(&mut self, stmt: &Statement) {
        let text = self.arg_text(stmt);
        let (digits, sym) = text
            .split_once(',')
            .map_or((text.as_str(), None), |(s, n)| {
                (s.trim_end(), Some(n.trim()))
            });
        let (digits, sign) = match digits.as_bytes().first() {
            Some(b'+') => (&digits[1..], 0xc),
            Some(b'-') => (&digits[1..], 0xd),
            _ => (digits, 0xf),
        };
        if digits.len() > 31 || !digits.bytes().all(|d| d.is_ascii_digit()) {
            self.diags
                .error(stmt.span, ".PACKED accepts up to 31 decimal digits");
            return;
        }
        if let Some(word) = sym {
            if word.is_empty()
                || !word.chars().all(name_char)
                || word.as_bytes()[0].is_ascii_digit()
            {
                self.diags
                    .error(stmt.span, "expected a symbol for the packed digit count");
                return;
            }
            let name = self.macro11_symbol(word, stmt.span);
            let value = self.exprs.int(digits.len() as u64, stmt.span);
            self.set_symbol(name, value, stmt.span);
        }
        let mut nibbles = vec![0; usize::from(digits.len().is_multiple_of(2))];
        nibbles.extend(digits.bytes().map(|d| d - b'0'));
        nibbles.push(sign);
        let bytes: Vec<_> = nibbles
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| (p[0] << 4) | p[1])
            .collect();
        self.emit_bytes(&bytes, stmt.span);
    }

    // Use a section-relative difference so earlier location-counter changes
    // are accounted for by layout. Both directives insert at most one zero.
    fn macro11_parity(&mut self, odd: bool, span: Span) {
        let here = self.anon_label(span);
        let base = self.section_symbol(self.cur);
        let here = self.exprs.alloc(ExprKind::SymId(here), span);
        let base = self.exprs.alloc(ExprKind::SymId(base), span);
        let mut offset = self
            .exprs
            .alloc(ExprKind::Binary(BinOp::Sub, here, base), span);
        let one = self.exprs.int(1, span);
        let implicit_base = if self.cur.0 == 0 {
            self.options.base_addr
        } else {
            0
        };
        if odd ^ (self.cur_section().origin.unwrap_or(implicit_base) & 1 != 0) {
            offset = self
                .exprs
                .alloc(ExprKind::Binary(BinOp::Add, offset, one), span);
        }
        let size = self
            .exprs
            .alloc(ExprKind::Binary(BinOp::And, offset, one), span);
        let fill = self.exprs.int(0, span);
        self.cur_section().push(Fragment::new(
            FragKind::Space {
                size,
                fill,
                resolved: 0,
            },
            span,
        ));
    }

    // DEC §6.10.2 defaults to .MAC. Resolve an include relative to
    // its containing source and support the host's lowercase spelling.
    fn macro11_include(&mut self, stmt: &Statement) {
        let TokKind::Str(i) = stmt.arg_cursor().peek().kind else {
            return;
        };
        let name = String::from_utf8_lossy(self.pool.get(i));
        let dir = self.sm.lookup(stmt.span.lo).and_then(|f| f.name.parent());
        let find = |name: &str| {
            dir.map(|dir| dir.join(name))
                .filter(|p| p.is_file())
                .or_else(|| self.find_include(name).filter(|p| p.is_file()))
        };
        let mut path = find(&name);
        if path.is_none() && std::path::Path::new(name.as_ref()).extension().is_none() {
            path = find(&format!("{name}.MAC")).or_else(|| find(&format!("{name}.mac")));
        }
        if let Some(path) = path {
            self.include(&path, stmt.span);
        } else {
            self.diags
                .error(stmt.span, format!("cannot find include file {name}"));
        }
    }

    pub(crate) fn macro11_directive(&mut self, stmt: &Statement, op: &str) -> bool {
        let mut cur = stmt.arg_cursor();
        let span = stmt.span;
        match op {
            ".title" | ".sbttl" | ".ident" | ".page" | ".list" | ".nlist" | ".cross"
            | ".nocross" => {}
            ".include" => self.macro11_include(stmt),
            ".end" => {
                if self.macro11.narg.is_some() || self.cond_top().is_some() {
                    self.diags
                        .error(span, ".END inside a macro or conditional block");
                    return true;
                }
                if !cur.at_end() {
                    self.parse_expr(&mut cur);
                    self.expect_end(&mut cur);
                }
                self.end_of_source = true;
            }
            ".limit" => self.macro11_limit(stmt),
            ".psect" | ".csect" | ".asect" | ".save" | ".restore" => self.macro11_section(stmt, op),
            ".nchr" | ".ntype" | ".narg" => self.macro11_attr(stmt, op),
            ".mdelete" | ".mcall" => loop {
                let Some((name, at)) = self.expect_name(&mut cur) else {
                    return true;
                };
                let word = self.interner.get(name).to_ascii_lowercase();
                let name = self.interner.intern(&word);
                if op == ".mdelete" {
                    self.macros.remove(&name);
                } else if !self.macros.contains_key(&name) {
                    self.diags
                        .error(at, format!("macro {word} is unavailable in this source"));
                }
                if cur.at_end() {
                    break;
                }
                cur.eat_punct(Punct::Comma);
            },
            ".error" | ".print" => {
                let mut msg = self.sm.span_text(span).to_string();
                if !cur.at_end()
                    && let Some(expr) = self.parse_expr(&mut cur)
                    && let Some(n) = self.eval_absolute(expr, "a message value")
                {
                    msg.push_str(&format!(" ({:06o})", n as u16));
                }
                let severity = if op == ".error" {
                    crate::diag::Severity::Error
                } else {
                    crate::diag::Severity::Note
                };
                self.diags
                    .emit(crate::diag::Diagnostic::new(severity, span, msg));
            }
            ".ift" | ".iff" | ".iftf" => {
                self.expect_end(&mut cur);
                let Some(test) = self.cond_top().map(|c| c.taken) else {
                    self.diags.error(span, format!("{op} without .IF"));
                    return true;
                };
                let select = op == ".iftf" || (op == ".ift") == test;
                self.set_cond_active(self.enclosing_cond_active() && select);
            }
            ".radix" => {
                let text = self.arg_text(stmt);
                self.macro11.radix = match text.parse::<u32>() {
                    _ if text.is_empty() => None,
                    Ok(n @ (2 | 8 | 10 | 16)) => Some(n),
                    _ => {
                        self.diags.error(span, ".RADIX requires 2, 8, 10 or 16");
                        return true;
                    }
                }
            }
            ".ascii" | ".asciz" | ".rad50" => self.macro11_text_data(stmt, op),
            ".packed" => self.macro11_packed(stmt),
            ".flt2" => self.macro11_floats(stmt, 2),
            ".flt4" => self.macro11_floats(stmt, 4),
            ".even" | ".odd" => {
                self.expect_end(&mut cur);
                self.macro11_parity(op == ".odd", span);
            }
            ".blkb" | ".blkw" => {
                let n = if cur.at_end() {
                    1
                } else {
                    let Some(e) = self.parse_expr(&mut cur) else {
                        return true;
                    };
                    let Some(n) = self.eval_absolute(e, "a block size") else {
                        return true;
                    };
                    self.expect_end(&mut cur);
                    n
                };
                if !(0..=65535).contains(&n) {
                    self.diags.error(span, "block size must be in 0..=65535");
                } else {
                    self.emit_pattern(
                        vec![0],
                        n as usize * if op == ".blkw" { 2 } else { 1 },
                        span,
                    );
                }
            }
            ".enabl" | ".dsabl" => {
                let enable = op == ".enabl";
                loop {
                    let Some((name, at)) = self.expect_name(&mut cur) else {
                        return true;
                    };
                    match self.interner.get(name) {
                        "LSB" => {
                            if enable {
                                self.macro11.new_block();
                            }
                            self.macro11.lsb = enable;
                        }
                        "LC" => self.macro11.uppercase = !enable,
                        "LCM" => self.macro11.lcm = enable,
                        "FPT" => self.macro11.fpt = enable,
                        "REG" => self.macro11.disable_reg = !enable,
                        "GBL" => {
                            // Remember the interval of expressions read with
                            // implicit globals disabled. A later definition
                            // or explicit .GLOBL may still satisfy a reference.
                            let start = self.exprs.len();
                            if let Some(range) = self
                                .macro11
                                .strict
                                .last_mut()
                                .filter(|r| r.end == usize::MAX)
                            {
                                if enable {
                                    range.end = start;
                                }
                            } else if !enable {
                                self.macro11.strict.push(start..usize::MAX);
                            }
                        }
                        "CDR" => self.macro11.card = enable,
                        "AMA" => self.arch_state.private = u64::from(enable),
                        "CRF" => {}
                        _ => self
                            .diags
                            .error(at, "unsupported MACRO-11 function control"),
                    }
                    if cur.eat_punct(Punct::Comma).is_none() {
                        break;
                    }
                }
                self.expect_end(&mut cur);
            }
            _ => return false,
        }
        true
    }
}
