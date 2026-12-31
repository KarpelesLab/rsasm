//! CC-RL bit terms and bit sections (R20UT3123EJ0115, pp. 468–469,
//! 478, 496–497, 502, 511 and 516). ELF labels locate bytes. A second
//! absolute symbol carries a public bit's position within its byte.

use super::*;
use crate::expr::ExprKind;
use crate::intern::Name;
use crate::lexer::Token;
use crate::parser::LabelDef;
use crate::section::SectionId;
use crate::symbol::SymbolValue;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub(crate) struct BitState {
    /// In a bit section. True for a 16-bit rather than saddr operand.
    active: Option<bool>,
    /// Next bit within the last allocated byte of each section.
    partial: HashMap<SectionId, (u32, u8)>,
    attrs: HashMap<SectionId, &'static str>,
    symbols: BTreeMap<Name, Bit>,
    /// Ordinary references are illegal even when the symbol is defined later.
    addresses: HashSet<(Name, Span)>,
}

impl BitState {
    pub(crate) fn contains(&self, name: Name) -> bool {
        self.symbols.contains_key(&name)
    }
}

struct Bit {
    span: Span,
    short_use: Option<Span>,
    position: Option<u8>,
    wide: bool,
    external: bool,
    companion: Option<Name>,
}

impl Assembler {
    pub(super) fn ccrl_enter(&mut self, attr: Attr, addr: Option<i64>, span: Span) {
        let section = self.cur;
        let class = match attr.name {
            ".sbss_bit" => ".sbss",
            ".bss_bit" => ".bss",
            ".bit" => ".bss",
            other => other,
        };
        let name = self.interner.get(self.section(section).name);
        if self
            .ccrl_bits
            .attrs
            .insert(section, class)
            .is_some_and(|old| old != class)
            || (matches!(name, ".sbss_bit" | ".bss_bit") && name != attr.name)
        {
            self.diags.error(
                span,
                format!(
                    "section `{name}` was already defined with a different relocation attribute"
                ),
            );
        }
        self.ccrl_bits.active = (attr.seg == Seg::Bits).then_some(
            attr.name == ".bss_bit" || addr.is_some_and(|v| !(0xffe20..=0xfff1f).contains(&v)),
        );
    }

    fn ccrl_bit(&mut self, name: Name, span: Span) -> &mut Bit {
        self.ccrl_bits.symbols.entry(name).or_insert(Bit {
            span,
            short_use: None,
            position: None,
            wide: false,
            external: false,
            companion: None,
        })
    }

    pub(super) fn ccrl_extbit(&mut self, cur: &mut Cursor<'_>) {
        let tok = cur.peek();
        let Some(name) = tok.ident() else {
            self.diags
                .error(tok.span, "expected an external bit symbol");
            return;
        };
        cur.advance();
        self.ccrl_bit(name, tok.span).external = true;
    }

    pub(super) fn ccrl_dbit(&mut self, stmt: &Statement) {
        if !stmt.labels.is_empty() {
            self.diags.error(
                stmt.span,
                "write a bit symbol before `.DBIT` without a colon",
            );
            return;
        }
        let Some(wide) = self.ccrl_bits.active else {
            self.diags
                .error(stmt.span, "`.DBIT` requires a bit section");
            return;
        };
        // Reserve the whole byte at the first bit. Reopening the section
        // continues that byte unless a .DS in the matching .DSEG intervened.
        let section = self.cur;
        let next = self.section(section).next_frag_index();
        let (frag, position) = match self.ccrl_bits.partial.get(&section) {
            Some(&(frag, pos)) if frag + 1 == next && pos < 8 => (frag, pos),
            _ => {
                let size = self.exprs.int(1, stmt.span);
                let fill = self.exprs.int(0, stmt.span);
                self.cur_section().push(Fragment::new(
                    FragKind::Space {
                        size,
                        fill,
                        resolved: 0,
                    },
                    stmt.span,
                ));
                (next, 0)
            }
        };
        self.ccrl_bits.partial.insert(section, (frag, position + 1));
        if let Some((name, span)) = stmt.symbol
            && let Some(id) = self.define_label(&LabelDef::Named(name, span))
        {
            self.symbols.get_mut(id).value = SymbolValue::Label { section, frag };
            let bit = self.ccrl_bit(name, span);
            bit.position = Some(position);
            bit.wide = wide;
        }
    }

    /// Attach a position to an ordinary ELF symbol only when the position
    /// must itself be referenced by name (forward, exported or imported).
    fn ccrl_position(&mut self, name: Name, span: Span) -> TokKind {
        if let Some(pos) = self.ccrl_bit(name, span).position {
            return TokKind::Int(pos.into());
        }
        let pos = self
            .interner
            .intern(&format!("__rsasm_bit_{}", self.interner.get(name)));
        self.ccrl_bit(name, span).companion = Some(pos);
        TokKind::Ident(pos)
    }

    pub(crate) fn bind_ccrl_bits(&mut self) {
        if self.ccrl_bits.symbols.is_empty() {
            return;
        }
        for node in &self.exprs.nodes {
            if let ExprKind::Sym(n) = node.kind
                && self.ccrl_bits.symbols.contains_key(&n)
                && !self.ccrl_bits.addresses.contains(&(n, node.span))
            {
                self.diags.error(
                    node.span,
                    format!(
                        "use DATAPOS or BITPOS to read bit symbol `{}` in an expression",
                        self.interner.get(n)
                    ),
                );
            }
        }
        for (name, bit) in std::mem::take(&mut self.ccrl_bits.symbols) {
            let id = self.symbols.intern(name, bit.span);
            let sym = self.symbols.get(id);
            let binding = sym.binding;
            if bit.wide
                && let Some(span) = bit.short_use
            {
                self.diags.error(
                    span,
                    "a forward bit outside saddr needs an explicit `!` address",
                );
            }
            if bit.external {
                if sym.is_defined()
                    || bit
                        .companion
                        .and_then(|n| self.symbols.lookup(n))
                        .is_some_and(|id| self.symbols.get(id).is_defined())
                    || self.macros.contains_key(&name)
                    || self.sections.iter().any(|s| s.name == name)
                {
                    self.diags.error(
                        bit.span,
                        format!(
                            "external bit symbol `{}` is already defined",
                            self.interner.get(name)
                        ),
                    );
                }
            } else if bit.position.is_none() {
                self.diags.error(
                    bit.span,
                    format!("`{}` is not a bit symbol", self.interner.get(name)),
                );
            } else if let Some(pos) = bit.position {
                if let SymbolValue::Expr(e) = sym.value
                    && let Some(value) = self.eval_ref(e).ok().and_then(|v| v.as_abs())
                    && !(0..=0xfffff).contains(&value)
                {
                    self.diags.error(
                        self.exprs.span(e),
                        "bit address must be in 0x00000 to 0xFFFFF",
                    );
                }
                if bit.companion.is_none() && binding == Binding::Local {
                    continue;
                }
                let n = bit.companion.unwrap_or_else(|| {
                    self.interner
                        .intern(&format!("__rsasm_bit_{}", self.interner.get(name)))
                });
                let companion = self.symbols.intern(n, bit.span);
                if !self.prepare_assignment(companion, bit.span, true) {
                    continue;
                }
                let sym = self.symbols.get_mut(companion);
                sym.binding = binding;
                sym.value = SymbolValue::Expr(self.exprs.int(pos.into(), bit.span));
                sym.def_span = bit.span;
                self.symbols.mark_defined(companion);
            }
        }
    }

    /// The bit separator has lower precedence than every arithmetic
    /// operator on either side. It can arrive glued to an identifier
    /// (port.2), to the second term (.2), or as a standalone dot.
    fn ccrl_split_bit(&mut self, toks: &[Token], insn: bool) -> Option<(Vec<Token>, u8, Token)> {
        for (i, &tok) in toks.iter().enumerate() {
            let parts = if let Some(n) = tok.ident() {
                let s = self.interner.get(n);
                let Some((left, right)) = s.rsplit_once('.') else {
                    continue;
                };
                // Periods are legal in symbol names. Outside a bit
                // instruction a non-numeric suffix by itself need not
                // designate a position. Section operators also generate
                // symbols containing the section's original spelling.
                if (left.is_empty() && i == 0)
                    || s.contains('\0')
                    || (!insn
                        && !left.is_empty()
                        && !right.bytes().all(|b| b.is_ascii_digit())
                        && (self.symbols.lookup(n).is_some()
                            || self
                                .interner
                                .lookup(right)
                                .and_then(|name| self.symbols.lookup(name))
                                .is_none()))
                {
                    continue;
                }
                Some((left.to_string(), right.to_string()))
            } else if tok.is_punct(Punct::Dot) {
                None
            } else {
                continue;
            };
            let mut head = toks[..i].to_vec();
            let mut tail = Vec::new();
            if let Some((left, right)) = parts {
                if !left.is_empty() {
                    head.push(Token {
                        kind: TokKind::Ident(self.interner.intern(&left)),
                        ..tok
                    });
                }
                if !right.is_empty() {
                    let kind = if right.bytes().all(|b| b.is_ascii_digit()) {
                        TokKind::Int(right.parse().unwrap_or(u64::MAX))
                    } else {
                        TokKind::Ident(self.interner.intern(&right))
                    };
                    tail.push(Token { kind, ..tok });
                }
            }
            tail.extend_from_slice(&toks[i + 1..]);
            let mut cur = Cursor::new(&tail);
            let e = self.parse_expr(&mut cur)?;
            self.expect_end(&mut cur);
            let n = self.eval_absolute(e, "bit position")?;
            if !(0..=7).contains(&n) {
                self.diags.error(tok.span, "bit position must be in 0 to 7");
                return None;
            }
            return Some((head, n as u8, tok));
        }
        None
    }

    /// Replace complete operator calls, leaving any enclosing selector
    /// or arithmetic expression in the token stream.
    fn ccrl_bit_terms(&mut self, stmt: &mut Statement) {
        let mut at = stmt.args;
        let args = &mut stmt.toks;
        while let Some(&[op, open, symbol, close]) = args.get(at..at + 4) {
            if let Some(word) = op.ident()
                && open.is_punct(Punct::LParen)
                && close.is_punct(Punct::RParen)
                && let Some(name) = symbol.ident()
            {
                let word = self.interner.get(word);
                let kind = if word.eq_ignore_ascii_case("DATAPOS") {
                    self.ccrl_bit(name, symbol.span);
                    self.ccrl_bits.addresses.insert((name, symbol.span));
                    symbol.kind
                } else if word.eq_ignore_ascii_case("BITPOS") {
                    self.ccrl_position(name, symbol.span)
                } else {
                    at += 1;
                    continue;
                };
                args.splice(at..at + 4, [Token { kind, ..symbol }]);
            }
            at += 1;
        }
    }

    // The manual quotes names containing periods in a bit operand
    // (page 428). Convert them after locating the separator.
    fn ccrl_unquote_bit(&mut self, tok: &mut Token) {
        if let TokKind::Str(i) = tok.kind
            && let Ok(word) = std::str::from_utf8(self.pool.get(i))
            && !word.is_empty()
            && !word.contains('\0')
        {
            tok.kind = TokKind::Ident(self.interner.intern(word));
        }
    }

    /// Use the normal RL78 operand grammar once the single bit operand
    /// has been separated. Branch destinations are not bit expressions.
    fn ccrl_bit_insn(&mut self, stmt: &mut Statement, mnemonic: Name) {
        let m = self.interner.get(mnemonic).to_ascii_lowercase();
        if !matches!(
            m.as_str(),
            "set1" | "clr1" | "mov1" | "and1" | "or1" | "xor1" | "bt" | "bf" | "btclr"
        ) {
            return;
        }
        let mut at = stmt.args;
        let args = &mut stmt.toks;
        let cy = |t: &Token| {
            t.ident()
                .is_some_and(|n| self.interner.get(n).eq_ignore_ascii_case("cy"))
        };
        if args.get(at).is_some_and(cy)
            && args.get(at + 1).is_some_and(|t| t.is_punct(Punct::Comma))
        {
            at += 2;
        }
        let end = args[at..]
            .iter()
            .position(|t| t.is_punct(Punct::Comma))
            .map_or(args.len(), |len| at + len);
        let target = &args[at..end];
        let (mut addr, pos) = if let Some((mut head, n, tok)) = self.ccrl_split_bit(target, true) {
            for t in &mut head {
                self.ccrl_unquote_bit(t);
            }
            (
                head,
                Token {
                    kind: TokKind::Int(n.into()),
                    ..tok
                },
            )
        } else {
            let mut addr = target.to_vec();
            let Some(last) = addr.last_mut() else { return };
            self.ccrl_unquote_bit(last);
            let tok = *last;
            let Some(name) = tok.ident() else { return };
            if !(target.len() == 1 || (target.len() == 2 && target[0].is_punct(Punct::Bang)))
                || self.interner.get(name).eq_ignore_ascii_case("cy")
            {
                return;
            }
            if target.len() == 1 && self.ccrl_bit(name, tok.span).wide {
                addr.insert(
                    0,
                    Token {
                        kind: TokKind::Punct(Punct::Bang),
                        ..tok
                    },
                );
            } else if target.len() == 1 {
                self.ccrl_bit(name, tok.span).short_use = Some(tok.span);
            }
            self.ccrl_bits.addresses.insert((name, tok.span));
            (
                addr,
                Token {
                    kind: self.ccrl_position(name, tok.span),
                    ..tok
                },
            )
        };
        addr.push(Token {
            kind: TokKind::Punct(Punct::Dot),
            ..pos
        });
        addr.push(pos);
        args.splice(at..end, addr);
    }

    pub(crate) fn ccrl_prepare_bits(&mut self, stmt: &mut Statement) -> bool {
        if self.ccrl_bits.active.is_some() {
            let allowed = match stmt.body {
                Some(Body::Directive { name, .. }) => {
                    let d = self.interner.get(name).to_ascii_lowercase();
                    d.starts_with('$')
                        || matches!(
                            d.as_str(),
                            ".bseg"
                                | ".dseg"
                                | ".cseg"
                                | ".section"
                                | ".dbit"
                                | ".equ"
                                | ".set"
                                | ".public"
                                | ".extbit"
                                | ".extern"
                                | ".end"
                        )
                }
                Some(Body::Assign { .. }) | None => true,
                _ => false,
            };
            if !allowed {
                self.diags
                    .error(stmt.span, "statement is not permitted in a bit section");
                return false;
            }
        }
        self.ccrl_bit_terms(stmt);
        match stmt.body {
            Some(Body::Assign { name, span }) => {
                let mut rhs = stmt.arg_cursor().rest().to_vec();
                if let Some((head, pos, _)) = self.ccrl_split_bit(&rhs, false) {
                    if stmt.args == 0
                        || !stmt.toks[stmt.args - 1]
                            .ident()
                            .is_some_and(|n| self.interner.get(n).eq_ignore_ascii_case(".equ"))
                    {
                        self.diags
                            .error(stmt.span, "a bit symbol requires `.EQU`, not `.SET`");
                        return false;
                    }
                    self.ccrl_bit(name, span).position = Some(pos);
                    rhs = head;
                }
                if let [tok] = &mut rhs[..]
                    && tok
                        .ident()
                        .is_some_and(|name| self.interner.get(name).eq_ignore_ascii_case("psw"))
                {
                    tok.kind = TokKind::Int(0xffffa);
                }
                stmt.toks.truncate(stmt.args);
                stmt.toks.extend(rhs);
            }
            Some(Body::Insn { mnemonic, .. }) => self.ccrl_bit_insn(stmt, mnemonic),
            _ => {}
        }
        true
    }
}
