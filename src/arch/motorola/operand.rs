//! Common operand fields and instruction assembly.
use super::*;
pub(super) use crate::arch::retro::common::{expr_of, operands, sole_ident, span_of};
use crate::expr::{BinOp, ExprKind, ExprRef, SymbolEnv, UnOp};
use crate::lexer::{Punct, Token};
use crate::section::{Fixup, FixupKind, LinkValue};
use crate::source::Span;

pub(super) fn opcode(code: u16) -> Variant {
    let [prefix, byte] = code.to_be_bytes();
    Variant::new(if prefix == 0 {
        vec![byte]
    } else {
        vec![prefix, byte]
    })
}

/// Most ALU operations have columns for immediate, direct, indexed and
/// extended, with consecutive high nibbles. A zero width denotes a store.
#[derive(Clone, Copy, Default)]
pub(super) struct Modes {
    pub imm: Option<(u16, u8)>,
    pub direct: Option<u16>,
    pub indexed: Option<u16>,
    pub extended: Option<u16>,
}

impl Modes {
    pub fn row(base: u16, width: u8) -> Self {
        Self {
            imm: (width != 0).then_some((base, width)),
            direct: Some(base + 0x10),
            indexed: Some(base + 0x20),
            extended: Some(base + 0x30),
        }
    }
}

pub(super) fn field(v: &mut Variant, expr: ExprRef, kind: FixupKind, span: Span) {
    let offset = v.bytes.len();
    v.bytes.resize(offset + kind.size as usize, 0);
    v.fixups.push(Fixup {
        offset: offset as u32,
        expr,
        kind,
        span,
    });
}

pub(super) fn data(v: &mut Variant, e: ExprRef, width: u8, span: Span) {
    field(v, e, FixupKind::data(width), span);
}

/// The PC wraps at 64 KiB. Compute a signed 16-bit displacement before
/// checking the range of the chosen instruction field. A difference
/// outside the range of two 16-bit addresses remains an error. Unresolved
/// targets retain the ordinary VOBJ or ELF PC-relative relocation.
pub(super) fn pc_field(width: u8, adjust: i8) -> FixupKind {
    FixupKind::pcrel(width, adjust).link(LinkValue::Split(|delta| {
        if (-65536..=65535).contains(&delta) {
            i64::from(delta as i16)
        } else {
            delta
        }
    }))
}

pub(super) fn relative(v: &mut Variant, e: ExprRef, width: u8, span: Span) {
    field(v, e, pc_field(width, width as i8), span);
}

pub(super) fn implied(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    code: u16,
) -> Option<Vec<Variant>> {
    if !insn.operands.is_empty() {
        cx.error(insn.span, "instruction takes no operands");
        return None;
    }
    Some(vec![opcode(code)])
}

pub(super) fn jump(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    code: u16,
    width: u8,
) -> Option<Vec<Variant>> {
    let mut v = opcode(code);
    let e = expr_of(cx, insn.operands, insn.span)?;
    relative(&mut v, e, width, insn.span);
    Some(vec![v])
}

pub(super) fn hash(t: &[Token]) -> Option<&[Token]> {
    let (first, rest) = t.split_first()?;
    first.is_punct(Punct::Hash).then_some(rest)
}

pub(super) fn immediate(cx: &mut AsmCtx<'_>, t: &[Token], span: Span) -> Option<ExprRef> {
    if let [first, rest @ ..] = t
        && (first.is_punct(Punct::Lt) || first.is_punct(Punct::Gt))
    {
        let op = if first.is_punct(Punct::Lt) {
            UnOp::Low
        } else {
            UnOp::High
        };
        let e = expr_of(cx, rest, span)?;
        return Some(cx.exprs.alloc(ExprKind::Unary(op, e), span));
    }
    expr_of(cx, t, span)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Size {
    Auto,
    Short,
    Long,
}

pub(super) fn size(t: &[Token]) -> (Size, &[Token]) {
    match t {
        [tok, rest @ ..] if tok.is_punct(Punct::Lt) => (Size::Short, rest),
        [tok, rest @ ..] if tok.is_punct(Punct::Gt) => (Size::Long, rest),
        _ => (Size::Auto, t),
    }
}

/// A direct operand occupies one byte but must lie in the selected 256-byte
/// page. Checking the full 16-bit value lets relaxation promote forward
/// references to extended mode before the low byte is written.
pub(super) fn page(base: i64) -> FixupKind {
    FixupKind::data(1)
        .with_field(16, 1)
        .with_limits(base, base + 255)
}

/// A DIRECT declaration determines the width of a relocatable address.
/// Local addresses in a flat image are checked against the actual page
/// during relaxation. A difference of two symbols carries no such promise.
fn declared_direct(cx: &AsmCtx<'_>, e: ExprRef) -> bool {
    if cx.format.is_flat() {
        return false;
    }
    let Some(value) = SymbolEnv::new(cx.exprs, cx.symbols).value(e) else {
        return false;
    };
    value.minus.is_none() && value.plus.is_some_and(|id| cx.symbols.get(id).zero_page)
}

/// A full address on a nonzero page must become an offset at link time.
/// Put the page subtraction into the VOBJ addend and retain the byte
/// range check. An explicitly short one-byte literal is already an offset.
pub(super) fn direct(
    cx: &mut AsmCtx<'_>,
    v: &mut Variant,
    e: ExprRef,
    allow_offset: bool,
    span: Span,
) {
    let base = cx.state.private;
    if base == 0 || (allow_offset && matches!(cx.constant(e), Some(0..=255))) {
        field(v, e, page(0), span);
    } else if cx.format == crate::output::Format::Vobj {
        let page_base = cx.exprs.int(base, span);
        let offset = cx
            .exprs
            .alloc(ExprKind::Binary(BinOp::Sub, e, page_base), span);
        field(v, offset, page(0), span);
    } else {
        field(v, e, page(base as i64), span);
    }
}

pub(super) fn memory(
    cx: &mut AsmCtx<'_>,
    t: &[Token],
    span: Span,
    modes: Modes,
) -> Option<Vec<Variant>> {
    if let Some(rest) = hash(t) {
        let Some((code, width)) = modes.imm else {
            cx.error(span, "instruction does not accept an immediate operand");
            return None;
        };
        let mut v = opcode(code);
        data(&mut v, immediate(cx, rest, span)?, width, span);
        return Some(vec![v]);
    }
    let (want, rest) = size(t);
    let e = expr_of(cx, rest, span)?;
    let want = if want == Size::Auto && modes.direct.is_some() && declared_direct(cx, e) {
        Size::Short
    } else {
        want
    };
    let mut variants = Vec::new();
    if want != Size::Long
        && let Some(code) = modes.direct
    {
        let mut v = opcode(code);
        direct(cx, &mut v, e, want == Size::Short, span);
        variants.push(v);
    }
    if want != Size::Short
        && let Some(code) = modes.extended
    {
        let mut v = opcode(code);
        data(&mut v, e, 2, span);
        variants.push(v);
    }
    if variants.is_empty() {
        cx.error(span, "instruction has no such addressing mode");
        return None;
    }
    Some(variants)
}
