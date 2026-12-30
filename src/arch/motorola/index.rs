//! MC6809 indexed addressing. A postbyte specifies the base, optional
//! indirection and the displacement format. HD6309 adds E, F and W offsets
//! and makes W available as a base via otherwise reserved postbytes.
use super::*;
use crate::lexer::{Punct, Token};
use crate::section::FixupKind;
use crate::source::Span;

pub(super) fn address(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    t: &[Token],
    span: Span,
    modes: Modes,
) -> Option<Vec<Variant>> {
    let (inner, indirect) = brackets(cx, t, span)?;
    let parts = operands(inner);
    if !indirect && parts.len() == 1 {
        return memory(cx, t, span, modes);
    }
    let Some(code) = modes.indexed else {
        cx.error(span, "instruction does not allow indexed addressing");
        return None;
    };
    let mut v = opcode(code);
    if let [absolute] = parts.as_slice()
        && indirect
    {
        v.bytes.push(0x9f);
        data(&mut v, expr_of(cx, absolute, span)?, 2, span);
        return Some(vec![v]);
    }
    let [off, base] = parts.as_slice() else {
        cx.error(span, "expected an address or offset,index register");
        return None;
    };
    let Some((reg, update)) = register(cx, base) else {
        cx.error(span_of(base, span), "expected an index register");
        return None;
    };
    let (want, offset) = size(off);
    if !off.is_empty() && offset.is_empty() {
        cx.error(span, "missing indexed displacement");
        return None;
    }
    if reg == "w" && cpu == Hd6309 {
        return w_index(cx, v, offset, update, indirect, want, span);
    }
    let ind = if indirect { 0x10 } else { 0 };
    let rr = match reg.as_str() {
        "x" => 0,
        "y" => 0x20,
        "u" => 0x40,
        "s" | "sp" => 0x60,
        "pc" | "pcr" if update == 0 && !offset.is_empty() => {
            return displacement(cx, v, offset, span, 0x8c | ind, want, true);
        }
        _ => {
            cx.error(span_of(base, span), "invalid index register or update");
            return None;
        }
    };
    let top = 0x80 | ind | rr;
    if offset.is_empty() {
        let low = match update {
            1 if !indirect => 0,
            2 => 1,
            -1 if !indirect => 2,
            -2 => 3,
            0 => 4,
            _ => {
                cx.error(span, "indirect auto-update requires a two-byte step");
                return None;
            }
        };
        v.bytes.push(top | low);
        return Some(vec![v]);
    }
    if update != 0 {
        cx.error(span, "auto-update cannot be combined with an offset");
        return None;
    }
    let accumulator = match sole_ident(cx, offset).as_deref() {
        Some("a") => Some(6),
        Some("b") => Some(5),
        Some("d") => Some(11),
        Some("e") if cpu == Hd6309 => Some(7),
        Some("f") if cpu == Hd6309 => Some(10),
        Some("w") if cpu == Hd6309 => Some(14),
        _ => None,
    };
    if let Some(low) = accumulator {
        if want != Size::Auto {
            cx.error(span, "register offset has no width modifier");
            return None;
        }
        v.bytes.push(top | low);
        return Some(vec![v]);
    }
    displacement(cx, v, offset, span, top | 8, want, false)
}

pub(super) fn brackets<'a>(
    cx: &mut AsmCtx<'_>,
    t: &'a [Token],
    span: Span,
) -> Option<(&'a [Token], bool)> {
    if let [left, inner @ .., right] = t
        && left.is_punct(Punct::LBracket)
        && right.is_punct(Punct::RBracket)
        && !inner.is_empty()
    {
        return Some((inner, true));
    }
    if t.iter()
        .any(|token| token.is_punct(Punct::LBracket) || token.is_punct(Punct::RBracket))
    {
        cx.error(span, "expected one address in matching brackets");
        return None;
    }
    Some((t, false))
}

/// Postincrement and predecrement use one or two signs.
pub(super) fn register(cx: &AsmCtx<'_>, t: &[Token]) -> Option<(String, i8)> {
    let (name, change) = match t {
        [r] => (r, 0),
        [r, p] if p.is_punct(Punct::Plus) => (r, 1),
        [r, p, q] if p.is_punct(Punct::Plus) && q.is_punct(Punct::Plus) => (r, 2),
        [m, r] if m.is_punct(Punct::Minus) => (r, -1),
        [m, n, r] if m.is_punct(Punct::Minus) && n.is_punct(Punct::Minus) => (r, -2),
        _ => return None,
    };
    Some((cx.name(name.ident()?).to_ascii_lowercase(), change))
}

fn w_index(
    cx: &mut AsmCtx<'_>,
    mut v: Variant,
    offset: &[Token],
    update: i8,
    indirect: bool,
    want: Size,
    span: Span,
) -> Option<Vec<Variant>> {
    let mode = match (update, offset.is_empty()) {
        (0, true) => 0x8f,
        (0, false) if want != Size::Short => 0xaf,
        (2, true) => 0xcf,
        (-2, true) => 0xef,
        _ => {
            cx.error(
                span,
                "W permits no offset, a word displacement or a double update",
            );
            return None;
        }
    };
    v.bytes.push(mode + u8::from(indirect));
    if !offset.is_empty() {
        data(&mut v, expr_of(cx, offset, span)?, 2, span);
    }
    Some(vec![v])
}

fn displacement(
    cx: &mut AsmCtx<'_>,
    v: Variant,
    offset: &[Token],
    span: Span,
    post: u8,
    want: Size,
    pc: bool,
) -> Option<Vec<Variant>> {
    let e = expr_of(cx, offset, span)?;
    let mut variants = vec![];
    if !pc && post & 0x10 == 0 && want == Size::Auto {
        let mut small = v.clone();
        let kind = FixupKind::data(1)
            .signed()
            .with_field(5, 1)
            .scatter(|word, n| word | (n as u64 & 31));
        field(&mut small, e, kind, span);
        *small.bytes.last_mut()? = post & 0x60;
        variants.push(small);
    }
    for width in [1, 2] {
        if (want == Size::Short && width == 2) || (want == Size::Long && width == 1) {
            continue;
        }
        let mut candidate = v.clone();
        candidate.bytes.push(post + width - 1);
        let kind = match (pc, width) {
            (true, _) => FixupKind::pcrel(width, width as i8),
            (false, 1) => FixupKind::data(1).signed(),
            _ => FixupKind::data(2),
        };
        field(&mut candidate, e, kind, span);
        variants.push(candidate);
    }
    Some(variants)
}
