//! Encoding and operand-parsing helpers shared by the 8-bit backends.

use crate::arch::AsmCtx;
use crate::cursor::Cursor;
use crate::expr::ExprRef;
use crate::lexer::{Punct, TokKind, Token};
use crate::section::{Fixup, FixupKind, Variant};
use crate::source::Span;

/// One instruction being built: opcode bytes plus the fixups that fill in its
/// operand fields.
///
/// All fields use the core fixup rules. Absolute integer literals which
/// already fit can be written here, with every other value left as a fixup
/// for normal resolution, relocation or diagnostics.
#[derive(Default)]
pub struct Enc {
    pub bytes: Vec<u8>,
    pub fixups: Vec<Fixup>,
}

impl Enc {
    pub fn new() -> Enc {
        Enc::default()
    }

    /// Begin with the opcode. Leave room for the operand fields, so even
    /// a long instruction can usually be built without reallocating.
    pub fn op(bytes: &[u8]) -> Enc {
        let mut enc = Enc::new();
        enc.bytes.extend_from_slice(bytes);
        enc
    }

    pub fn byte(&mut self, b: u8) {
        self.bytes.push(b);
    }

    fn field(&mut self, size: u8, e: ExprRef, kind: FixupKind, span: Span) {
        // Nearly all instructions with operands have exactly one fixup.
        // Vec's first push would reserve room for four of these large records.
        if self.fixups.is_empty() {
            self.fixups.reserve_exact(1);
        }
        self.fixups.push(Fixup {
            offset: self.bytes.len() as u32,
            expr: e,
            kind,
            span,
        });
        self.bytes.extend(std::iter::repeat_n(0u8, size as usize));
    }

    /// Only a literal is independent of symbol binding and layout. Use
    /// the same range check and write as the later fixup pass. Retain an
    /// invalid literal so it gets the usual diagnostic at the operand.
    fn absolute(&mut self, cx: &AsmCtx<'_>, e: ExprRef, kind: FixupKind, span: Span) {
        if let crate::expr::ExprKind::Int(v) = cx.exprs.get(e).kind
            && kind.fits(v as i64 as i128)
        {
            let start = self.bytes.len();
            self.bytes.resize(start + kind.size as usize, 0);
            kind.write(
                crate::arch::Endian::Little,
                &mut self.bytes[start..],
                v as i64,
            );
        } else {
            self.field(kind.size, e, kind, span);
        }
    }

    /// A little-endian immediate or absolute address.
    pub(super) fn data(&mut self, cx: &AsmCtx<'_>, size: u8, e: ExprRef, span: Span) {
        self.absolute(cx, e, FixupKind::data(size), span);
    }

    /// A direct-page offset, including the byte in an indirect operand.
    pub(super) fn direct_page(&mut self, cx: &AsmCtx<'_>, e: ExprRef, span: Span) {
        self.absolute(cx, e, FixupKind::data(1).with_limits(0, 0xff), span);
    }

    /// An 8-bit operand: an immediate, or a zero-page / port address.
    pub fn imm8(&mut self, e: ExprRef, span: Span) {
        self.field(1, e, FixupKind::data(1), span);
    }

    /// An 8080/8085 immediate, with the source dialect's byte range.
    pub fn intel_imm8(&mut self, cx: &AsmCtx<'_>, e: ExprRef, span: Span) {
        if cx.intel_words {
            self.absolute(cx, e, FixupKind::intel_byte(), span);
        } else {
            self.imm8(e, span);
        }
    }

    /// An 8-bit address with no negative spelling: an MCS-51 direct or bit
    /// address, where `-1` is refused rather than read as FFH.
    pub fn addr8(&mut self, e: ExprRef, span: Span) {
        self.field(1, e, FixupKind::data(1).with_limits(0, 0xff), span);
    }

    /// LDH stores the low byte of an offset or an address in the $ff00
    /// page. Validate on resolution so a forward offset works like a literal.
    pub fn high_page(&mut self, e: ExprRef, span: Span) {
        let kind = FixupKind::data(1)
            .with_field(16, 1)
            .with_limits(0, 0xffff)
            .accepting(|v| matches!(v, 0..=0xff | 0xff00..=0xffff))
            .with_range_hint("expected a byte offset or an address in $ff00..$ffff");
        self.field(1, e, kind, span);
    }

    /// A block move address contributes just its bank byte. Range-check the
    /// complete address before extracting it, including for a forward label.
    pub fn bank24(&mut self, e: ExprRef, span: Span) {
        let kind = FixupKind::data(1)
            .with_field(24, 1)
            .with_limits(0, 0xffffff)
            .parts(&[(16, 8, 0)]);
        self.field(1, e, kind, span);
    }

    /// A signed 8-bit displacement, as in `(IX+d)`.
    pub fn disp8(&mut self, e: ExprRef, span: Span) {
        self.field(1, e, FixupKind::data(1).signed(), span);
    }

    /// A 16-bit little-endian address or immediate.
    pub fn imm16(&mut self, e: ExprRef, span: Span) {
        self.field(2, e, FixupKind::data(2), span);
    }

    /// A branch displacement measured from the *following* instruction, which
    /// is what `adjust = 1` says: the fixup byte is the last of the
    /// instruction, so the next one starts one byte past it.
    pub fn rel8(&mut self, e: ExprRef, span: Span) {
        self.field(1, e, FixupKind::pcrel(1, 1), span);
    }

    /// A Rabbit 4000 pointer or extended address.
    pub fn imm32(&mut self, e: ExprRef, span: Span) {
        self.field(4, e, FixupKind::data(4), span);
    }

    /// A W65C816 or Rabbit long address.
    pub fn addr24(&mut self, e: ExprRef, span: Span) {
        self.field(3, e, FixupKind::data(3).with_limits(0, 0xffffff), span);
    }

    /// 16-bit displacement. The 65CE02 counts from the high operand byte,
    /// the W65C816 counts from the following opcode.
    pub fn rel16(&mut self, e: ExprRef, span: Span, adjust: i8) {
        self.field(2, e, FixupKind::pcrel(2, adjust), span);
    }

    pub fn into_variant(self) -> Variant {
        Variant {
            bytes: self.bytes,
            fixups: self.fixups,
        }
    }

    /// The usual return of an encoder: exactly one candidate encoding.
    pub fn done(self) -> Option<Vec<Variant>> {
        Some(vec![self.into_variant()])
    }
}

/// Splits the operand tokens on top-level commas.
///
/// An empty slice means no operands at all, which is how an implied-mode
/// instruction arrives.
pub fn operands(toks: &[Token]) -> Vec<&[Token]> {
    Cursor::new(toks).split_commas()
}

/// The identifier an operand consists of, lowercased, if it is exactly one.
///
/// Register and condition names are recognised this way rather than by a
/// dedicated token, so `b` reaches the backend as an ordinary symbol name and
/// is only treated as a register where the instruction expects one.
pub fn sole_ident(cx: &AsmCtx<'_>, toks: &[Token]) -> Option<String> {
    match toks {
        [t] => t.ident().map(|n| cx.name(n).to_ascii_lowercase()),
        _ => None,
    }
}

/// Parses `toks` as a complete expression, reporting anything left over.
pub fn expr_of(cx: &mut AsmCtx<'_>, toks: &[Token], span: Span) -> Option<ExprRef> {
    if toks.is_empty() {
        cx.error(span, "expected an operand");
        return None;
    }
    let mut cur = Cursor::new(toks);
    let e = cx.expr_parser().parse(&mut cur)?;
    if !cur.at_end() {
        cx.error(cur.remaining_span(), "unexpected tokens after the operand");
        return None;
    }
    Some(e)
}

/// Span covering a slice of operand tokens, falling back to the whole
/// instruction when the slice is empty.
pub fn span_of(toks: &[Token], fallback: Span) -> Span {
    match (toks.first(), toks.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => fallback,
    }
}

/// True when `toks` is a parenthesised group covering the whole slice, as in
/// `(hl)` or `(1234)` but not `(1)+(2)`.
pub fn parenthesised(toks: &[Token]) -> bool {
    let Some(first) = toks.first() else {
        return false;
    };
    if !first.is_punct(Punct::LParen) {
        return false;
    }
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate() {
        match t.kind {
            TokKind::Punct(Punct::LParen) => depth += 1,
            TokKind::Punct(Punct::RParen) => {
                depth -= 1;
                if depth == 0 {
                    return i + 1 == toks.len();
                }
            }
            _ => {}
        }
    }
    false
}

/// The contents of a parenthesised group, `(` and `)` stripped.
pub fn inside_parens(toks: &[Token]) -> &[Token] {
    match toks {
        [_, rest @ .., _] => rest,
        _ => &[],
    }
}

/// Reports "unknown instruction", the diagnostic every backend ends with.
pub fn unknown(
    cx: &mut AsmCtx<'_>,
    span: Span,
    arch: &str,
    mnemonic: &str,
) -> Option<Vec<Variant>> {
    cx.error(span, format!("unknown {arch} instruction `{mnemonic}`"));
    None
}

/// Reports operands that no form of `mnemonic` accepts.
pub fn bad_operands(cx: &mut AsmCtx<'_>, span: Span, mnemonic: &str) -> Option<Vec<Variant>> {
    cx.error(span, format!("invalid operands for `{mnemonic}`"));
    None
}
