//! x86 operand parsing, for both AT&T and Intel syntax.
//!
//! Both parsers produce the same [`Operand`], so the instruction matcher and
//! encoder never need to know which syntax the source used. The two grammars
//! differ more than the sigils suggest:
//!
//! ```text
//! AT&T    seg:disp(base, index, scale)   $imm   %reg   *%reg   label(%rip)
//! Intel   seg:disp[base + index*scale]     imm    reg    [reg]   [rip + label]
//! ```

use super::reg::{self, Reg, RegClass};
use crate::arch::{AsmCtx, Syntax};
use crate::cursor::Cursor;
use crate::expr::{ExprKind, ExprRef};
use crate::lexer::{Punct, TokKind, Token};
use crate::source::Span;
use std::borrow::Cow;

/// Register names and size qualifiers usually already have their lookup spelling.
fn lowercase(text: &str) -> Cow<'_, str> {
    if text.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(text.to_ascii_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

#[derive(Clone, Debug)]
pub struct Mem {
    pub seg: Option<Reg>,
    pub base: Option<Reg>,
    pub index: Option<Reg>,
    pub scale: u8,
    pub disp: Option<ExprRef>,
    /// `disp(%rip)` / `[rip + disp]`.
    pub rip_relative: bool,
    /// Address-size of the base/index registers, in bytes.
    pub addr_size: u8,
    /// NASM's `[qword address]`, requesting a full-width absolute address.
    pub force_moffs: bool,
    /// Written in parentheses or brackets, rather than as a bare address. A
    /// bare address can also be a direct branch target.
    pub bracketed: bool,
    pub span: Span,
}

impl Mem {
    fn empty(span: Span) -> Mem {
        Mem {
            seg: None,
            base: None,
            index: None,
            scale: 1,
            disp: None,
            rip_relative: false,
            addr_size: 8,
            force_moffs: false,
            bracketed: false,
            span,
        }
    }
}

/// AVX-512 embedded rounding control, written as a pseudo-operand.
///
/// `{rn-sae}` and its siblings both pick a rounding mode and suppress
/// floating-point exceptions; `{sae}` only suppresses them. Both ride in the
/// EVEX `b` bit, with the mode in the `L'L` field that would otherwise hold
/// the vector length — which is why they only exist on 512-bit forms.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum RoundCtl {
    Rn,
    Rd,
    Ru,
    Rz,
    /// `{sae}`: exception suppression with the default rounding mode.
    Sae,
}

impl RoundCtl {
    pub fn from_name(name: &str) -> Option<RoundCtl> {
        Some(match name {
            "rn-sae" => RoundCtl::Rn,
            "rd-sae" => RoundCtl::Rd,
            "ru-sae" => RoundCtl::Ru,
            "rz-sae" => RoundCtl::Rz,
            "sae" => RoundCtl::Sae,
            _ => return None,
        })
    }

    /// The `L'L` value this mode encodes.
    ///
    /// `{sae}` has no mode to store, and the field is then ignored by the CPU;
    /// GNU as and llvm-mc both leave it zero rather than the vector length, so
    /// rsasm does too.
    pub fn ll(self) -> u8 {
        match self {
            RoundCtl::Rn | RoundCtl::Sae => 0,
            RoundCtl::Rd => 1,
            RoundCtl::Ru => 2,
            RoundCtl::Rz => 3,
        }
    }

    pub fn is_sae_only(self) -> bool {
        self == RoundCtl::Sae
    }
}

/// Operand qualifiers, including AVX-512 decorators.
#[derive(Copy, Clone, Default, Debug)]
pub struct Decor {
    /// NASM STRICT inhibits immediate shortening.
    pub strict: bool,
    /// Writemask register from `{%k1}`. `k0` is never a writemask — it is the
    /// encoding for "unmasked" — so writing it is rejected.
    pub mask: Option<Reg>,
    /// `{z}`: masked-out elements are zeroed instead of left untouched.
    pub zeroing: bool,
    /// A `{1toN}` broadcast decorator.
    pub broadcast: Option<Broadcast>,
    /// Span covering the decorators, for diagnostics about them.
    pub span: Span,
}

/// A `{1toN}` decorator as written.
///
/// N is redundant — it is the element count the instruction already implies —
/// so it is only kept to check the source against.
#[derive(Copy, Clone, Debug)]
pub struct Broadcast {
    pub span: Span,
    /// The N the source wrote, read straight off its `BadNumber` token.
    pub count: u32,
}

impl Decor {
    pub fn is_empty(&self) -> bool {
        self.mask.is_none() && !self.zeroing && self.broadcast.is_none()
    }
}

#[derive(Clone, Debug)]
pub enum OperandKind {
    Reg(Reg),
    Imm(ExprRef),
    Mem(Mem),
    /// A branch target given as a plain label or expression.
    #[allow(dead_code)]
    Rel(ExprRef),
    /// `jmp *%rax` / `jmp rax`: an indirect branch through a register or
    /// memory operand.
    Indirect(Box<OperandKind>),
    /// `{rn-sae}` and friends, which the source writes in the operand list but
    /// which encode as bits rather than as an operand.
    Rounding(RoundCtl),
    /// A direct far pointer, `seg:offset` in Intel syntax. AT&T writes the
    /// two halves as separate immediates, `ljmp $seg, $offset`, and the
    /// matcher pairs them up.
    FarPtr {
        seg: ExprRef,
        off: ExprRef,
    },
}

#[derive(Clone, Debug)]
pub struct Operand {
    pub kind: OperandKind,
    /// Explicit operand size in bytes from `dword ptr` or an AT&T suffix.
    pub size_hint: Option<u8>,
    pub decor: Decor,
    pub span: Span,
}

impl Operand {
    pub fn reg(&self) -> Option<Reg> {
        match &self.kind {
            OperandKind::Reg(r) => Some(*r),
            _ => None,
        }
    }

    pub fn is_mem(&self) -> bool {
        matches!(self.kind, OperandKind::Mem(_))
    }

    pub fn rounding(&self) -> Option<RoundCtl> {
        match &self.kind {
            OperandKind::Rounding(r) => Some(*r),
            _ => None,
        }
    }

    pub fn describe(&self) -> String {
        match &self.kind {
            OperandKind::Reg(r) => format!("register `{}`", reg::name_of(*r)),
            OperandKind::Imm(_) => "an immediate".into(),
            OperandKind::Mem(_) => "a memory operand".into(),
            OperandKind::Rel(_) => "a branch target".into(),
            OperandKind::Indirect(_) => "an indirect branch target".into(),
            OperandKind::Rounding(_) => "a rounding-control decorator".into(),
            OperandKind::FarPtr { .. } => "a far pointer".into(),
        }
    }
}

/// Maps `byte`/`word`/`dword`/`qword`/`xmmword` to a width in bytes.
pub fn size_keyword(name: &str) -> Option<u8> {
    Some(match name {
        "byte" => 1,
        "word" => 2,
        "dword" => 4,
        "qword" => 8,
        "fword" => 6,
        "tbyte" | "tword" => 10,
        "xmmword" | "oword" => 16,
        "ymmword" => 32,
        "zmmword" => 64,
        _ => return None,
    })
}

pub struct OperandParser<'c, 'a> {
    pub cx: &'c mut AsmCtx<'a>,
    pub syntax: Syntax,
    /// Address size in bytes implied by the current mode.
    pub addr_size: u8,
    /// The instruction has a relative form, so `short` and `near` name a
    /// displacement width here rather than being names of their own.
    pub relative: bool,
    /// The instruction gives the base and index different roles, as in
    /// a tile base and its row stride. Neither can stand in for the other.
    pub preserve_base: bool,
}

impl OperandParser<'_, '_> {
    pub fn parse(&mut self, cur: &mut Cursor<'_>) -> Option<Operand> {
        match self.syntax {
            Syntax::Att => self.parse_att(cur),
            Syntax::Intel => self.parse_intel(cur),
        }
    }

    fn expr(&mut self, cur: &mut Cursor<'_>) -> Option<ExprRef> {
        let mut p = self.cx.expr_parser();
        p.parse(cur)
    }

    // ---- AVX-512 decorators -----------------------------------------------

    /// Reads a `{rn-sae}`-style pseudo-operand.
    ///
    /// Returns `None` when the brace group is not a rounding mode, having
    /// consumed nothing, so the caller can go on to try a masked operand.
    fn try_rounding(&mut self, cur: &mut Cursor<'_>) -> Option<Option<Operand>> {
        let TokKind::Ident(n) = cur.nth(1).kind else {
            return None;
        };
        let head = self.cx.interner.get(n).to_ascii_lowercase();
        // `{sae}` is one token; `{rn-sae}` lexes as `rn`, `-`, `sae`.
        let (name, len) = if cur.nth(2).is_punct(Punct::Minus) {
            let TokKind::Ident(m) = cur.nth(3).kind else {
                return None;
            };
            (format!("{head}-{}", self.cx.interner.get(m)), 4)
        } else {
            (head, 2)
        };
        let ctl = RoundCtl::from_name(&name.to_ascii_lowercase())?;
        let start = cur.peek().span;
        for _ in 0..len {
            cur.advance();
        }
        let close = cur.peek();
        if cur.eat_punct(Punct::RBrace).is_none() {
            self.cx
                .error(close.span, "expected `}` to close a rounding decorator");
            return Some(None);
        }
        Some(Some(Operand {
            kind: OperandKind::Rounding(ctl),
            size_hint: None,
            decor: Decor::default(),
            span: start.to(close.span),
        }))
    }

    /// Reads `ccmp`'s and `ctest`'s `{dfv=of,sf,zf,cf}` pseudo-suffix, and
    /// answers with the flag mask in the bit order `EVEX.vvvv` keeps.
    ///
    /// GNU as writes it between the mnemonic and the first operand with no
    /// comma, in either syntax, so it is read off the instruction line rather
    /// than parsed as an operand. Returns `None`, having consumed nothing,
    /// when the brace group is not one; `Some(None)` when it is malformed,
    /// having said so.
    pub(super) fn dfv_suffix(&mut self, cur: &mut Cursor<'_>) -> Option<Option<(u8, Span)>> {
        let TokKind::Ident(n) = cur.nth(1).kind else {
            return None;
        };
        if !self.cx.interner.get(n).eq_ignore_ascii_case("dfv") || !cur.nth(2).is_punct(Punct::Eq) {
            return None;
        }
        let start = cur.peek().span;
        cur.advance();
        cur.advance();
        cur.advance();
        // The four flags, in the bit order `EVEX.vvvv` keeps them. An empty
        // list is the default and means all four read as clear.
        let mut mask = 0u8;
        while !cur.check_punct(Punct::RBrace) {
            let tok = cur.peek();
            let TokKind::Ident(f) = tok.kind else {
                self.cx
                    .error(tok.span, "expected `of`, `sf`, `zf` or `cf` in `{dfv=...}`");
                return Some(None);
            };
            cur.advance();
            let bit = match self.cx.interner.get(f).to_ascii_lowercase().as_str() {
                "of" => 8,
                "sf" => 4,
                "zf" => 2,
                "cf" => 1,
                other => {
                    self.cx.error(
                        tok.span,
                        format!("`{other}` is not one of `of`, `sf`, `zf` and `cf`"),
                    );
                    return Some(None);
                }
            };
            if mask & bit != 0 {
                self.cx
                    .error(tok.span, "the same flag is named twice in `{dfv=...}`");
                return Some(None);
            }
            mask |= bit;
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        let close = cur.peek();
        if cur.eat_punct(Punct::RBrace).is_none() {
            self.cx
                .error(close.span, "expected `}` to close `{dfv=...}`");
            return Some(None);
        }
        Some(Some((mask, start.to(close.span))))
    }

    /// An operand that starts with `{`, which can only be a rounding mode.
    fn rounding_operand(&mut self, cur: &mut Cursor<'_>) -> Option<Operand> {
        if let Some(o) = self.try_rounding(cur) {
            return o;
        }
        self.cx.error(
            cur.remaining_span(),
            "expected a rounding-control decorator: `{rn-sae}`, `{rd-sae}`, `{ru-sae}`, `{rz-sae}` or `{sae}`",
        );
        None
    }

    /// Reads any run of `{...}` decorators that follows an operand.
    fn decorators(&mut self, cur: &mut Cursor<'_>) -> Option<Decor> {
        let mut decor = Decor::default();
        while cur.check_punct(Punct::LBrace) {
            let open = cur.advance();
            self.one_decorator(cur, &mut decor, open.span)?;
            let close = cur.peek();
            if cur.eat_punct(Punct::RBrace).is_none() {
                self.cx
                    .error(close.span, "expected `}` to close an operand decorator");
                return None;
            }
            decor.span = if decor.span.is_dummy() {
                open.span.to(close.span)
            } else {
                decor.span.to(close.span)
            };
        }
        Some(decor)
    }

    fn one_decorator(&mut self, cur: &mut Cursor<'_>, decor: &mut Decor, open: Span) -> Option<()> {
        // `{1toN}`. It starts with a digit, so it reaches here as a
        // `BadNumber` token carrying its text; inside a decorator that is not
        // an error, it is the broadcast count.
        if let TokKind::Int(_) | TokKind::BadNumber(_) = cur.peek().kind {
            let tok = cur.advance();
            let count = match tok.kind {
                TokKind::BadNumber(name) => {
                    let text = self.cx.name(name).to_string();
                    match text.strip_prefix("1to").and_then(|n| n.parse::<u32>().ok()) {
                        Some(n) => n,
                        None => {
                            self.cx.error(
                                tok.span,
                                format!(
                                    "`{{{text}}}` is not a broadcast decorator; expected `{{1toN}}`"
                                ),
                            );
                            return None;
                        }
                    }
                }
                // A well-formed integer is never a broadcast count.
                _ => {
                    self.cx
                        .error(tok.span, "expected `1toN` in a broadcast decorator");
                    return None;
                }
            };
            if decor.broadcast.is_some() {
                self.cx
                    .error(tok.span, "duplicate broadcast decorator on one operand");
                return None;
            }
            decor.broadcast = Some(Broadcast {
                span: tok.span,
                count,
            });
            return Some(());
        }

        let masked = cur.eat_punct(Punct::Percent).is_some();
        let tok = cur.peek();
        let TokKind::Ident(n) = tok.kind else {
            self.cx.error(
                open.to(tok.span),
                "expected `z`, a mask register or `1toN` in an operand decorator",
            );
            return None;
        };
        cur.advance();
        let text = lowercase(self.cx.interner.get(n));
        if text == "z" && !masked {
            if decor.zeroing {
                self.cx.error(tok.span, "duplicate `{z}` decorator");
                return None;
            }
            decor.zeroing = true;
            return Some(());
        }
        match reg::lookup(&text) {
            Some(r) if r.class == RegClass::Mask => {
                if !masked && super::requires_register_prefix(self.cx.state) {
                    self.cx.error(tok.span, "expected `%` before mask register");
                    return None;
                }
                if r.num == 0 {
                    // `k0` is the encoding for "no writemask", so it can never
                    // be named as one; the source almost certainly meant k1-k7.
                    self.cx
                        .error(tok.span, "`k0` cannot be used as a writemask register");
                    return None;
                }
                if decor.mask.is_some() {
                    self.cx
                        .error(tok.span, "an operand may carry only one writemask");
                    return None;
                }
                decor.mask = Some(r);
                Some(())
            }
            _ => {
                self.cx.error(
                    tok.span,
                    format!("`{text}` is not a mask register or operand decorator"),
                );
                None
            }
        }
    }

    // ---- AT&T -------------------------------------------------------------

    fn parse_att(&mut self, cur: &mut Cursor<'_>) -> Option<Operand> {
        let start = cur.peek().span;

        // A lone `{rn-sae}` is an operand of its own in AT&T syntax, written
        // before the sources.
        if cur.check_punct(Punct::LBrace) {
            return self.rounding_operand(cur);
        }

        // `*` marks an indirect branch target.
        if cur.eat_punct(Punct::Star).is_some() {
            let inner = self.parse_att(cur)?;
            return Some(Operand {
                kind: OperandKind::Indirect(Box::new(inner.kind)),
                size_hint: inner.size_hint,
                decor: inner.decor,
                span: start.to(inner.span),
            });
        }

        // `$imm`
        if cur.eat_punct(Punct::Dollar).is_some() {
            let e = self.expr(cur)?;
            return Some(Operand {
                kind: OperandKind::Imm(e),
                size_hint: None,
                decor: Decor::default(),
                span: start.to(self.cx.exprs.span(e)),
            });
        }

        // `%reg`, or `%seg:` introducing a memory operand.
        if self.att_reg_start(cur.peek()) {
            let r = self.att_register(cur)?;
            if r.class == RegClass::Segment && cur.check_punct(Punct::Colon) {
                cur.advance();
                let mut m = self.att_memory(cur, start)?;
                m.seg = Some(r);
                let span = start.to(m.span);
                let decor = self.decorators(cur)?;
                return Some(Operand {
                    kind: OperandKind::Mem(m),
                    size_hint: None,
                    decor,
                    span,
                });
            }
            let decor = self.decorators(cur)?;
            return Some(Operand {
                kind: OperandKind::Reg(r),
                size_hint: Some(r.size),
                decor,
                span: start,
            });
        }

        // Anything else is a memory operand: `disp`, `disp(...)` or `(...)`.
        let m = self.att_memory(cur, start)?;
        let span = start.to(m.span);
        let decor = self.decorators(cur)?;
        Some(Operand {
            kind: OperandKind::Mem(m),
            size_hint: None,
            decor,
            span,
        })
    }

    fn att_reg_start(&self, tok: Token) -> bool {
        tok.is_punct(Punct::Percent)
            || !super::requires_register_prefix(self.cx.state)
                && tok
                    .ident()
                    .is_some_and(|n| self.register(&lowercase(self.cx.name(n))).is_some())
    }

    fn att_register(&mut self, cur: &mut Cursor<'_>) -> Option<Reg> {
        let pct = cur.peek();
        cur.eat_punct(Punct::Percent);
        let tok = cur.peek();
        let TokKind::Ident(n) = tok.kind else {
            self.cx
                .error(pct.span.to(tok.span), "expected a register name after `%`");
            return None;
        };
        cur.advance();
        let text = lowercase(self.cx.interner.get(n));
        match reg::lookup(&text).or_else(|| reg::no_index(&text, self.cx.state)) {
            Some(r) if r.class == RegClass::St => self.st_index(cur, r),
            Some(r) if self.cx.state.bits != 64 && r.only_64() => {
                self.cx.error(
                    pct.span.to(tok.span),
                    format!("`%{text}` is only available in 64-bit mode"),
                );
                None
            }
            Some(r) => Some(r),
            None => {
                self.cx
                    .error(pct.span.to(tok.span), format!("unknown register `%{text}`"));
                None
            }
        }
    }

    /// The `(n)` of `st(n)`, if one follows `st`.
    fn st_index(&mut self, cur: &mut Cursor<'_>, top: Reg) -> Option<Reg> {
        if !cur.check_punct(Punct::LParen) {
            return Some(top);
        }
        let open = cur.advance();
        let tok = cur.advance();
        let close = cur.peek();
        let n = match tok.kind {
            TokKind::Int(v) => reg::st(u8::try_from(v).unwrap_or(u8::MAX)),
            _ => None,
        };
        let Some(r) = n else {
            self.cx.error(
                open.span.to(tok.span),
                "an x87 stack register is `st(0)` to `st(7)`",
            );
            return None;
        };
        if cur.eat_punct(Punct::RParen).is_none() {
            self.cx
                .error(close.span, "expected `)` after the x87 stack index");
            return None;
        }
        Some(r)
    }

    /// `disp(base, index, scale)`, any part of which may be absent.
    fn att_memory(&mut self, cur: &mut Cursor<'_>, start: Span) -> Option<Mem> {
        let mut m = Mem::empty(start);
        m.addr_size = self.addr_size;

        // A parenthesized expression is still a displacement. An address
        // tuple starts with a register or a comma, e.g. (,%rax,2).
        if !cur.check_punct(Punct::LParen)
            || !(self.att_reg_start(cur.nth(1)) || cur.nth(1).is_punct(Punct::Comma))
        {
            m.disp = Some(self.expr(cur)?);
        }

        if cur.eat_punct(Punct::LParen).is_none() {
            m.span = start.to(cur.peek().span.shrink_to_lo());
            return Some(m);
        }
        m.bracketed = true;
        if cur.check_punct(Punct::RParen) {
            self.cx.error(cur.peek().span, "empty memory address");
            return None;
        }

        // base
        if self.att_reg_start(cur.peek()) {
            let r = self.att_register(cur)?;
            if r.class == RegClass::Rip {
                m.rip_relative = true;
                m.addr_size = r.size;
            } else if r.class == RegClass::Gpr {
                m.base = Some(r);
                m.addr_size = r.size;
            } else {
                self.cx.error(cur.peek().span, "invalid base register");
                return None;
            }
        }

        // index and scale
        if cur.eat_punct(Punct::Comma).is_some() {
            if self.att_reg_start(cur.peek()) {
                let r = self.att_register(cur)?;
                if !r.valid_index() {
                    self.cx.error(
                        cur.peek().span,
                        format!("`%{}` cannot be used as an index register", reg::name_of(r)),
                    );
                    return None;
                }
                m.index = Some(r);
                note_addr_size(&mut m, r);
            }
            // GNU as also accepts (base,scale) and ignores the scale
            // when there is no index. A comma after a real index can
            // leave the scale implicit.
            if m.index.is_none()
                || cur.eat_punct(Punct::Comma).is_some() && !cur.check_punct(Punct::RParen)
            {
                let tok = cur.peek();
                let e = self.expr(cur)?;
                match self.cx.constant(e) {
                    Some(s @ (1 | 2 | 4 | 8)) if m.index.is_some() => m.scale = s as u8,
                    Some(1) => {}
                    Some(2 | 4 | 8) => {
                        self.cx
                            .diags
                            .warning(tok.span, "scale ignored without an index register");
                    }
                    _ => {
                        self.cx.error(tok.span, "scale must be 1, 2, 4 or 8");
                        return None;
                    }
                }
            }
        }

        let close = cur.peek();
        if cur.eat_punct(Punct::RParen).is_none() {
            self.cx
                .error(close.span, "expected `)` to close a memory operand");
            return None;
        }
        m.span = start.to(close.span);
        Some(m)
    }

    // ---- Intel ------------------------------------------------------------

    fn register(&self, name: &str) -> Option<Reg> {
        reg::lookup_in_mode(name, self.cx.state.bits).or_else(|| reg::no_index(name, self.cx.state))
    }

    /// Recognize a register only at the start of an operand or address
    /// term. Elsewhere '%' can be the remainder operator.
    fn intel_reg_name(&self, cur: &Cursor<'_>, at: usize) -> Option<(crate::intern::Name, bool)> {
        let prefixed =
            cur.nth(at).is_punct(Punct::Percent) && self.cx.dialect == crate::lexer::Dialect::Gas;
        if !prefixed && super::requires_register_prefix(self.cx.state) {
            return None;
        }
        Some((cur.nth(at + usize::from(prefixed)).ident()?, prefixed))
    }

    fn parse_intel(&mut self, cur: &mut Cursor<'_>) -> Option<Operand> {
        // GCC wraps a typed memory operand in another pair of brackets
        // for TLS descriptor calls: `call [QWORD PTR [rax+x@TLSCALL]]`.
        // Parse the qualified operand once, then require the outer close.
        if self.cx.dialect == crate::lexer::Dialect::Gas
            && cur.check_punct(Punct::LBracket)
            && cur
                .nth(1)
                .ident()
                .is_some_and(|n| size_keyword(&lowercase(self.cx.name(n))).is_some())
            && cur
                .nth(2)
                .ident()
                .is_some_and(|n| self.cx.name(n).eq_ignore_ascii_case("ptr"))
        {
            let open = cur.advance();
            let mut op = self.intel_operand(cur)?;
            let OperandKind::Mem(m) = &mut op.kind else {
                self.cx
                    .error(op.span, "expected a memory operand inside brackets");
                return None;
            };
            let Some(close) = cur.eat_punct(Punct::RBracket) else {
                self.cx
                    .error(cur.peek().span, "expected `]` to close a memory operand");
                return None;
            };
            m.bracketed = true;
            m.span = open.span.to(close.span);
            op.span = m.span;
            if op.decor.is_empty() {
                op.decor = self.decorators(cur)?;
            }
            return Some(op);
        }
        self.intel_operand(cur)
    }

    fn intel_operand(&mut self, cur: &mut Cursor<'_>) -> Option<Operand> {
        let start = cur.peek().span;
        let gas = self.cx.dialect == crate::lexer::Dialect::Gas;
        let mut size_hint = None;

        if cur.check_punct(Punct::LBrace) {
            return self.rounding_operand(cur);
        }

        let is_strict = |cur: &Cursor<'_>| {
            self.cx.dialect == crate::lexer::Dialect::Nasm
                && cur
                    .peek()
                    .ident()
                    .is_some_and(|n| self.cx.name(n).eq_ignore_ascii_case("strict"))
        };
        let mut strict = is_strict(cur);
        if strict {
            cur.advance();
        }

        // `dword ptr [...]`, or just `dword [...]` as NASM allows.
        if let TokKind::Ident(n) = cur.peek().kind {
            let text = lowercase(self.cx.interner.get(n));
            if let Some(sz) = size_keyword(&text) {
                // Only a size keyword if what follows can start an operand;
                // `byte` might legitimately be a symbol name. NASM makes the
                // size words reserved, so there it also qualifies an
                // immediate: `mov [eax], byte 1`.
                let next = cur.nth(1);
                let looks_like_ptr = matches!(next.kind, TokKind::Ident(m)
                    if self.cx.interner.get(m).eq_ignore_ascii_case("ptr"))
                    || next.is_punct(Punct::LBracket);
                let nasm_hint = self.cx.dialect == crate::lexer::Dialect::Nasm
                    && !next.is_eol()
                    && !next.is_punct(Punct::Comma);
                if looks_like_ptr || nasm_hint {
                    cur.advance();
                    if let TokKind::Ident(m) = cur.peek().kind
                        && self.cx.interner.get(m).eq_ignore_ascii_case("ptr")
                    {
                        cur.advance();
                    }
                    size_hint = Some(sz);
                }
            }
        }

        if !strict && size_hint.is_some() && is_strict(cur) {
            cur.advance();
            strict = true;
        }
        if strict
            && (cur.check_punct(Punct::LBracket)
                || cur.peek().ident().is_some_and(|n| {
                    reg::lookup_in_mode(&self.cx.name(n).to_ascii_lowercase(), self.cx.state.bits)
                        .is_some()
                }))
        {
            self.cx.error(start, "`strict` requires an immediate");
            return None;
        }
        let mut distance_keyword = false;
        // NASM names a branch's width in front of the target instead, with
        // `short` for the one-byte displacement and `near` for the mode's
        // full-width one. Both are the width of the displacement, so they
        // land in the same field a size keyword would, and `near` is the
        // width that gets written rather than the width of the row: two
        // bytes in 16-bit code.
        if size_hint.is_none()
            && self.relative
            && self.cx.dialect == crate::lexer::Dialect::Nasm
            && let TokKind::Ident(n) = cur.peek().kind
        {
            let text = lowercase(self.cx.interner.get(n));
            let width = match text.as_ref() {
                "short" => Some(1),
                "near" => Some(if self.cx.state.bits == 16 { 2 } else { 4 }),
                _ => None,
            };
            let next = cur.nth(1);
            if let Some(w) = width
                && !next.is_eol()
                && !next.is_punct(Punct::Comma)
            {
                cur.advance();
                distance_keyword = true;
                if text != "near" || !next.is_punct(Punct::LBracket) {
                    size_hint = Some(w);
                }
            }
        }

        // A bare register or a segment qualifying the following address.
        let mut segment = None;
        if let Some((n, prefixed)) = self.intel_reg_name(cur, 0) {
            let text = lowercase(self.cx.interner.get(n));
            // NASM spells x87 stack registers ST0 through ST7. Keep those
            // names available as symbols in the GNU syntaxes.
            if self.cx.dialect == crate::lexer::Dialect::Nasm
                && let [b's', b't', n @ b'0'..=b'7'] = text.as_bytes()
            {
                cur.advance();
                return Some(Operand {
                    kind: OperandKind::Reg(reg::st(n - b'0').unwrap()),
                    size_hint: size_hint.or(Some(10)),
                    decor: self.decorators(cur)?,
                    span: start,
                });
            }
            if let Some(r) = self.register(&text) {
                if prefixed {
                    cur.advance();
                }
                cur.advance();
                let r = if r.class == RegClass::St {
                    self.st_index(cur, r)?
                } else {
                    r
                };
                if r.class == RegClass::Segment && cur.eat_punct(Punct::Colon).is_some() {
                    segment = Some(r);
                    if !cur.check_punct(Punct::LBracket) {
                        if !gas {
                            self.cx
                                .error(cur.peek().span, "expected `[` to start a memory operand");
                            return None;
                        }
                        if let Some((n, _)) = self.intel_reg_name(cur, 0)
                            && self.register(&lowercase(self.cx.name(n))).is_some()
                        {
                            self.cx
                                .error(cur.peek().span, "a register address requires brackets");
                            return None;
                        }
                    }
                } else {
                    let decor = self.decorators(cur)?;
                    return Some(Operand {
                        kind: OperandKind::Reg(r),
                        size_hint: size_hint.or(Some(r.size)),
                        decor,
                        span: start,
                    });
                }
            }
        }

        if cur.check_punct(Punct::LBracket) {
            return self.intel_memory(cur, start, segment, None, size_hint);
        }

        // `offset sym` and GCC's `OFFSET FLAT:sym` are immediates.
        let offset = segment.is_none()
            && matches!(cur.peek().kind, TokKind::Ident(n)
            if self.cx.interner.get(n).eq_ignore_ascii_case("offset"))
            && !cur.nth(1).is_punct(Punct::Comma)
            && !cur.nth(1).is_eol();
        if offset {
            cur.advance();
            if gas
                && cur.nth(1).is_punct(Punct::Colon)
                && let Some(n) = cur.peek().ident()
            {
                let name = lowercase(self.cx.name(n));
                if name == "flat"
                    || reg::lookup(&name).is_some_and(|r| r.class == RegClass::Segment)
                {
                    cur.advance();
                    cur.advance();
                }
            }
        }

        // Otherwise an immediate or branch target; the matcher decides which.
        let e = self.expr(cur)?;
        // GAS accepts displacement expressions before the bracketed
        // address and segment-relative references without any brackets.
        if gas && !offset && (segment.is_some() || cur.check_punct(Punct::LBracket)) {
            return self.intel_memory(cur, start, segment, Some(e), size_hint);
        }
        // `seg:offset`, a direct far branch target.
        if !offset && cur.eat_punct(Punct::Colon).is_some() {
            if distance_keyword {
                self.cx
                    .error(start, "a far pointer cannot be short or near");
                return None;
            }
            if self.cx.dialect == crate::lexer::Dialect::Nasm
                && let Some(name) = cur.peek().ident()
                && let Some(w) = size_keyword(&self.cx.name(name).to_ascii_lowercase())
            {
                if size_hint.is_some_and(|h| h != w) {
                    self.cx.error(start, "conflicting far pointer offset sizes");
                    return None;
                }
                size_hint = Some(w);
                cur.advance();
            }
            let off = self.expr(cur)?;
            return Some(Operand {
                kind: OperandKind::FarPtr { seg: e, off },
                size_hint,
                decor: Decor::default(),
                span: start.to(self.cx.exprs.span(off)),
            });
        }
        // A value that is not a known constant names an address, and without
        // `offset` an address in GNU Intel syntax means the memory there:
        // `mov eax, sym` is a load. A branch reads the same operand as its
        // target. NASM writes memory in brackets only, so there it is the
        // address.
        if !offset
            && self.cx.dialect != crate::lexer::Dialect::Nasm
            && self.cx.constant(e).is_none()
        {
            return self.intel_memory(cur, start, None, Some(e), size_hint);
        }
        Some(Operand {
            kind: OperandKind::Imm(e),
            size_hint,
            decor: Decor {
                strict,
                ..Decor::default()
            },
            span: start.to(self.cx.exprs.span(e)),
        })
    }

    /// A displacement, a bracketed address, or their sum. Keeping them in
    /// one expression preserves relocations in `sym@modifier[reg+addend]`.
    fn intel_memory(
        &mut self,
        cur: &mut Cursor<'_>,
        start: Span,
        segment: Option<Reg>,
        disp: Option<ExprRef>,
        size_hint: Option<u8>,
    ) -> Option<Operand> {
        let mut m = Mem::empty(start);
        m.addr_size = self.addr_size;
        m.seg = segment;
        m.disp = disp;
        if let Some(e) = disp {
            m.span = start.to(self.cx.exprs.span(e));
        }
        if cur.eat_punct(Punct::LBracket).is_some() {
            m.bracketed = true;
            m = self.intel_brackets(cur, m)?;
        }
        Some(Operand {
            span: m.span,
            kind: OperandKind::Mem(m),
            size_hint,
            decor: self.decorators(cur)?,
        })
    }

    fn intel_brackets(&mut self, cur: &mut Cursor<'_>, mut m: Mem) -> Option<Mem> {
        // NASM accepts address qualifiers on either side of the segment,
        // e.g. `[rel fs:x]`, `[fs:rel x]` or `[qword abs fs:x]`.
        let mut force_abs = false;
        while let TokKind::Ident(n) = cur.peek().kind {
            let text = lowercase(self.cx.interner.get(n));
            match text.as_ref() {
                "abs" | "rel" if !m.rip_relative && !force_abs => {
                    force_abs = text == "abs";
                    m.rip_relative = !force_abs;
                }
                "qword" if self.cx.dialect == crate::lexer::Dialect::Nasm && !m.force_moffs => {
                    m.force_moffs = true;
                }
                _ if cur.nth(1).is_punct(Punct::Colon) => {
                    let Some(r) = reg::lookup(&text).filter(|r| r.class == RegClass::Segment)
                    else {
                        break;
                    };
                    if m.seg.replace(r).is_some() {
                        self.cx
                            .error(cur.peek().span, "same type of prefix used twice");
                        return None;
                    }
                    cur.advance();
                }
                _ => break,
            }
            cur.advance();
        }

        // Terms are accumulated into a displacement expression as they are
        // recognised, so `[rax + 4*8 + sym]` folds naturally.
        let mut disp = m.disp;
        let mut negate_next = cur.eat_punct(Punct::Minus).is_some();
        loop {
            if cur.check_punct(Punct::RBracket) || cur.at_end() {
                self.cx
                    .error(cur.peek().span, "expected an address term inside brackets");
                return None;
            }
            let term = self.intel_term(cur, &mut m, negate_next)?;
            if let Some(e) = term {
                let e = if negate_next {
                    let span = self.cx.exprs.span(e);
                    self.cx
                        .exprs
                        .alloc(ExprKind::Unary(crate::expr::UnOp::Neg, e), span)
                } else {
                    e
                };
                disp = Some(match disp {
                    None => e,
                    Some(prev) => {
                        let span = self.cx.exprs.span(prev).to(self.cx.exprs.span(e));
                        self.cx
                            .exprs
                            .alloc(ExprKind::Binary(crate::expr::BinOp::Add, prev, e), span)
                    }
                });
            }
            // A trailing WRT applies to the entire displacement even
            // when the last term in brackets was a register.
            if self.cx.format == crate::output::Format::Omf
                && self.cx.dialect == crate::lexer::Dialect::Nasm
                && let Some(e) = disp
                && cur
                    .peek()
                    .ident()
                    .is_some_and(|n| self.cx.name(n).eq_ignore_ascii_case("wrt"))
            {
                disp = Some(self.cx.expr_parser().nasm_wrt(cur, e)?);
            }
            match cur.peek().kind {
                TokKind::Punct(Punct::Plus) => {
                    cur.advance();
                    negate_next = false;
                }
                TokKind::Punct(Punct::Minus) => {
                    cur.advance();
                    negate_next = true;
                }
                // Adjacent brackets in GAS add terms to the same address,
                // as in `table[rax][rcx*4]`.
                TokKind::Punct(Punct::RBracket)
                    if self.cx.dialect == crate::lexer::Dialect::Gas
                        && cur.nth(1).is_punct(Punct::LBracket) =>
                {
                    cur.advance();
                    cur.advance();
                    negate_next = false;
                }
                TokKind::Punct(Punct::RBracket) => break,
                _ => {
                    let t = cur.peek();
                    self.cx
                        .error(t.span, "expected `+`, `-` or `]` in memory operand");
                    return None;
                }
            }
        }

        let close = cur.peek();
        if cur.eat_punct(Punct::RBracket).is_none() {
            self.cx
                .error(close.span, "expected `]` to close a memory operand");
            return None;
        }
        m.disp = disp;
        m.span = m.span.to(close.span);
        // NASM turns an index with nothing else into a base: `[esi*1]` is
        // `[esi]`, and `[esi*2]` is `[esi+esi*1]`. Both are what an
        // index-only address means, and both are four bytes shorter, since
        // an index with no base needs a displacement it does not otherwise
        // have. GNU as writes the long form for either, so the dialect
        // decides. This is after the whole operand has been read, because
        // `[esi*2+eax]` does have a base and must keep the scale it was
        // written with.
        if self.cx.dialect == crate::lexer::Dialect::Nasm
            && !self.preserve_base
            && m.base.is_none()
            && let Some(r) = m.index
            && !r.is_vector()
            && matches!(m.scale, 1 | 2)
        {
            m.base = Some(r);
            if m.scale == 1 {
                m.index = None;
            } else {
                m.scale = 1;
            }
        }
        // 16-bit addressing pairs `bx` or `bp` with `si` or `di`, and ModRM
        // encodes the pair rather than an order, so `[si+bx]` is `[bx+si]`.
        if let (Some(b), Some(i)) = (m.base, m.index)
            && b.size == 2
            && i.size == 2
            && m.scale == 1
            && matches!(b.num, 6 | 7)
            && matches!(i.num, 3 | 5)
        {
            m.base = Some(i);
            m.index = Some(b);
        }
        // `default rel` makes a reference to a symbol RIP-relative when it has
        // no register of its own and was not written `[abs …]`. A pure number
        // stays absolute. FS and GS have their own bases and need an
        // explicit `rel`, even when `default rel` is in effect.
        let default_rel = self.cx.state.features & crate::arch::FEATURE_DEFAULT_REL != 0;
        if default_rel
            && !m.seg.is_some_and(|s| matches!(s.num, 4 | 5))
            && !force_abs
            && !m.rip_relative
            && m.base.is_none()
            && m.index.is_none()
            && m.disp.is_some_and(|e| self.disp_is_symbolic(e))
        {
            m.rip_relative = true;
        }
        if m.force_moffs && (self.cx.state.bits != 64 || m.base.is_some() || m.index.is_some()) {
            self.cx.error(
                m.span,
                "a qword address requires a bare address in 64-bit mode",
            );
            return None;
        }
        Some(m)
    }

    /// Whether a displacement expression names a symbol, so `default rel`
    /// applies to it. A plain constant does not.
    fn disp_is_symbolic(&self, e: ExprRef) -> bool {
        use crate::expr::ExprKind::*;
        match &self.cx.exprs.get(e).kind {
            Sym(_) | SymId(_) | Here | SectionStart | LocalRef(..) => true,
            Unary(_, a) | Modifier(_, a) => self.disp_is_symbolic(*a),
            Binary(_, a, b) => self.disp_is_symbolic(*a) || self.disp_is_symbolic(*b),
            Int(_) => false,
        }
    }

    /// One `+`-separated term inside `[...]`. Registers are stored into `m`;
    /// anything else is returned as part of the displacement.
    fn intel_term(
        &mut self,
        cur: &mut Cursor<'_>,
        m: &mut Mem,
        negated: bool,
    ) -> Option<Option<ExprRef>> {
        // `reg` or `reg*scale`
        if let Some((n, prefixed)) = self.intel_reg_name(cur, 0) {
            let text = lowercase(self.cx.interner.get(n));
            if let Some(r) = self.register(&text) {
                if prefixed {
                    cur.advance();
                }
                let tok = cur.advance();
                if negated {
                    self.cx.error(
                        tok.span,
                        "a register cannot be subtracted in a memory operand",
                    );
                    return None;
                }
                if r.class == RegClass::Rip {
                    if m.rip_relative {
                        self.cx
                            .error(tok.span, "an address can have only one instruction pointer");
                        return None;
                    }
                    m.rip_relative = true;
                    m.addr_size = r.size;
                    return Some(None);
                }
                // A vector register here is a VSIB index, as gather and
                // scatter use. EIZ and RIZ also occupy the index field.
                let index_only = r.is_vector() || r.class == RegClass::NoIndex;
                if r.class != RegClass::Gpr && !index_only {
                    self.cx.error(
                        tok.span,
                        "only general-purpose registers may address memory",
                    );
                    return None;
                }
                if index_only && m.index.is_some() {
                    self.cx
                        .error(tok.span, "a memory operand may have only one index");
                    return None;
                }
                // A vector register is always the index, never the base, so
                // `[zmm1]` does not silently become base-relative addressing.
                if index_only && !cur.check_punct(Punct::Star) {
                    m.index = Some(r);
                    note_addr_size(m, r);
                    return Some(None);
                }
                // `reg * scale` makes it the index.
                if cur.check_punct(Punct::Star) {
                    cur.advance();
                    let stok = cur.peek();
                    // Only the scale itself, not the `+ disp` that may follow.
                    let e = self.intel_disp_term(cur)?;
                    // NASM folds `reg*3`, `reg*5` and `reg*9` into
                    // `reg + reg*2/4/8` when there is no base yet, since
                    // those scales have no encoding of their own.
                    if let Some(s @ (3 | 5 | 9)) = self.cx.constant(e)
                        && self.cx.dialect == crate::lexer::Dialect::Nasm
                        && !self.preserve_base
                        && m.base.is_none()
                        && m.index.is_none()
                        && r.valid_index()
                    {
                        m.base = Some(r);
                        m.index = Some(r);
                        m.scale = (s - 1) as u8;
                        note_addr_size(m, r);
                        return Some(None);
                    }
                    let Some(s @ (1 | 2 | 4 | 8)) = self.cx.constant(e) else {
                        self.cx.error(stok.span, "scale must be 1, 2, 4 or 8");
                        return None;
                    };
                    if m.index.is_some() {
                        self.cx.error(
                            tok.span,
                            "a memory operand may have only one index register",
                        );
                        return None;
                    }
                    if !r.valid_index() {
                        // `[esp*1]` is the one scale that needs no index at
                        // all, and NASM reads it as the base it means. The
                        // fold at the end of `intel_memory` cannot do this
                        // one, because by then the operand has been refused.
                        if s == 1
                            && m.base.is_none()
                            && self.cx.dialect == crate::lexer::Dialect::Nasm
                        {
                            m.base = Some(r);
                            note_addr_size(m, r);
                            return Some(None);
                        }
                        self.cx.error(
                            tok.span,
                            format!("`{}` cannot be used as an index register", reg::name_of(r)),
                        );
                        return None;
                    }
                    m.index = Some(r);
                    m.scale = s as u8;
                    note_addr_size(m, r);
                    return Some(None);
                }
                // First bare register is the base, a second becomes the index.
                if m.base.is_none() {
                    m.base = Some(r);
                } else if m.index.is_none() {
                    if !r.valid_index() {
                        // `[rax + rsp]` is invalid, but `[rsp + rax]` is fine:
                        // swap so the unusable register becomes the base.
                        if !self.preserve_base && m.base.is_some_and(|b| b.valid_index()) {
                            m.index = m.base;
                            m.base = Some(r);
                        } else {
                            self.cx.error(
                                tok.span,
                                format!(
                                    "`{}` cannot be used as an index register",
                                    reg::name_of(r)
                                ),
                            );
                            return None;
                        }
                    } else {
                        m.index = Some(r);
                    }
                } else {
                    self.cx
                        .error(tok.span, "too many registers in a memory operand");
                    return None;
                }
                note_addr_size(m, r);
                return Some(None);
            }
        }

        // `scale * reg`
        if let TokKind::Int(v) = cur.peek().kind
            && cur.nth(1).is_punct(Punct::Star)
            && let Some((n, prefixed)) = self.intel_reg_name(cur, 2)
        {
            let text = lowercase(self.cx.interner.get(n));
            if let Some(r) = self.register(&text) {
                let tok = cur.peek();
                if negated {
                    self.cx.error(
                        tok.span,
                        "a register cannot be subtracted in a memory operand",
                    );
                    return None;
                }
                if m.index.is_some() {
                    self.cx.error(
                        tok.span,
                        "a memory operand may have only one index register",
                    );
                    return None;
                }
                if !matches!(v, 1 | 2 | 4 | 8) {
                    self.cx.error(tok.span, "scale must be 1, 2, 4 or 8");
                    return None;
                }
                if !r.valid_index() {
                    self.cx.error(
                        tok.span,
                        format!("`{}` cannot be used as an index register", reg::name_of(r)),
                    );
                    return None;
                }
                cur.set_pos(cur.pos() + 3 + usize::from(prefixed));
                m.index = Some(r);
                m.scale = v as u8;
                note_addr_size(m, r);
                return Some(None);
            }
        }

        // Everything else contributes to the displacement. Parse at a
        // precedence above `+`/`-` so those stay term separators.
        let e = self.intel_disp_term(cur)?;
        Some(Some(e))
    }

    /// A displacement term: a full expression except that top-level `+` and
    /// `-` are left for [`Self::intel_memory`] to consume.
    fn intel_disp_term(&mut self, cur: &mut Cursor<'_>) -> Option<ExprRef> {
        let sub = take_until_term_break(cur);
        let mut sub_cur = Cursor::new(sub);
        let e = {
            let mut p = self.cx.expr_parser();
            p.parse(&mut sub_cur)?
        };
        if !sub_cur.at_end() && !sub_cur.is_empty() {
            self.cx
                .error(sub_cur.peek().span, "unexpected token in memory operand");
            return None;
        }
        Some(e)
    }
}

/// Records the address size a base or index register implies.
///
/// A VSIB index is a vector register, which says nothing about how wide the
/// address is: that still comes from the base, or from the mode.
fn note_addr_size(m: &mut Mem, r: Reg) {
    if matches!(r.class, RegClass::Gpr | RegClass::NoIndex) {
        m.addr_size = r.size;
    }
}

/// Consumes tokens up to the next top-level `+`, `-` or `]`.
fn take_until_term_break<'t>(cur: &mut Cursor<'t>) -> &'t [Token] {
    let rest = cur.rest();
    let mut depth = 0i32;
    let mut end = rest.len();
    for (i, t) in rest.iter().enumerate() {
        match t.kind {
            TokKind::Punct(Punct::LParen | Punct::LBracket) => depth += 1,
            TokKind::Punct(Punct::RParen) => depth -= 1,
            TokKind::Punct(Punct::RBracket) => {
                if depth == 0 {
                    end = i;
                    break;
                }
                depth -= 1;
            }
            TokKind::Punct(Punct::Plus | Punct::Minus) if depth == 0 && i > 0 => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    let out = &rest[..end];
    cur.set_pos(cur.pos() + end);
    out
}
