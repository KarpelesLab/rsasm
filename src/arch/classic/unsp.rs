//! Sunplus µ'nSP ISA 1.0 and 1.1 share their instruction formats.
//! Words are little-endian. The core's section and symbol offsets are byte
//! offsets, while CPU address fields and jump distances count words.
use super::*;
use crate::expr::{BinOp, ExprKind};

fn reg(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u16> {
    let name = sole_ident(cx, arg)?;
    Some(match name.as_str() {
        "sp" => 0,
        "bp" => 5,
        "sr" => 6,
        "pc" => 7,
        _ => reg_num(&name, 7)? as u16,
    })
}
fn memory(ts: &[Token]) -> Option<&[Token]> {
    match ts {
        [a, v @ .., b]
            if (a.is_punct(Punct::LBracket) && b.is_punct(Punct::RBracket))
                || (a.is_punct(Punct::LParen) && b.is_punct(Punct::RParen)) =>
        {
            Some(v)
        }
        _ => None,
    }
}

fn word(w: u16) -> Variant {
    Variant::new(w.to_le_bytes().to_vec())
}
fn single(w: u16) -> Encoding {
    Some(vec![word(w)])
}

// Literals are already word addresses. Scale label references at the
// leaves, so that "table+1" still means one word after table.
fn words(cx: &mut AsmCtx<'_>, e: ExprRef) -> ExprRef {
    // VOBJ symbol values and addends are already expressed in words.
    if cx.format == crate::output::Format::Vobj || cx.constant(e).is_some() {
        return e;
    }
    let span = cx.exprs.span(e);
    let k = match cx.exprs.get(e).kind {
        ExprKind::Binary(op, a, b) => {
            let a = words(cx, a);
            let b = words(cx, b);
            ExprKind::Binary(op, a, b)
        }
        ExprKind::Unary(op, a) => ExprKind::Unary(op, words(cx, a)),
        _ => ExprKind::Binary(BinOp::Div, e, cx.exprs.int(2, span)),
    };
    cx.exprs.alloc(k, span)
}

// The core resolves a local relative branch in octets, even in a VOBJ
// section. Keep a symbolic target intact and convert only its addend.
fn byte_target(cx: &mut AsmCtx<'_>, e: ExprRef) -> ExprRef {
    let span = cx.exprs.span(e);
    if cx.format == crate::output::Format::Vobj && cx.constant(e).is_none() {
        return match cx.exprs.get(e).kind {
            ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub), a, b) => {
                let a = byte_target(cx, a);
                let b = byte_target(cx, b);
                cx.exprs.alloc(ExprKind::Binary(op, a, b), span)
            }
            _ => e,
        };
    }
    let scale = cx.exprs.int(2, span);
    cx.exprs.alloc(ExprKind::Binary(BinOp::Mul, e, scale), span)
}

fn far(v: &mut Variant, op: u16, e: ExprRef, span: Span) {
    let offset = v.bytes.len() as u32;
    v.bytes.extend(op.to_le_bytes());
    v.bytes.extend([0, 0]);
    let kind = FixupKind::data(4)
        .with_limits(0, 0x3fffff)
        .parts(&[(16, 6, 0), (0, 16, 16)]);
    field(v, offset, e, kind, span);
}

fn branch(cx: &mut AsmCtx<'_>, m: &str, ts: &[Token], span: Span) -> Encoding {
    const COND: [&str; 15] = [
        "jb", "jae", "jge", "jl", "jne", "je", "jpl", "jmi", "jbe", "ja", "jle", "jg", "jvc",
        "jvs", "jmp",
    ];
    let long = m.starts_with('l');
    let name = m.strip_prefix('l').unwrap_or(m);
    let name = match name {
        "jz" => "je",
        "jnz" => "jne",
        "jc" => "jae",
        "jnc" => "jb",
        _ => name,
    };
    let Some(cc) = COND.iter().position(|&c| c == name) else {
        return bad_operands(cx, span, m);
    };
    let op = 0x0e00 | (cc as u16) << 12;
    let e = expr_of(cx, ts, span)?;
    let address = words(cx, e);
    let target = byte_target(cx, address);
    let mut short = word(op);
    let k = FixupKind::pcrel(2, 2)
        .with_field(8, 2)
        .with_limits(-126, 126)
        .scatter(|w, x| {
            w | if x < 0 {
                0x40 | (-x / 2) as u64
            } else {
                (x / 2) as u64
            }
        });
    field(&mut short, 0, target, k, span);
    if !long {
        return Some(vec![short]);
    }
    // Adjacent condition numbers are complements. Skip two GOTO words.
    let mut full = if cc == 14 {
        Variant::new(vec![])
    } else {
        word((op ^ 0x1000) | 2)
    };
    far(&mut full, 0xfe80, address, span);
    Some(vec![short, full])
}

fn stack(cx: &mut AsmCtx<'_>, m: &str, args: &[&[Token]], span: Span) -> Encoding {
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, span, m);
    let (low, high, ptr) = match args {
        [a, b, ptr] => (*a, *b, Some(*ptr)),
        [range, ptr] if memory(ptr).is_some() => match range {
            [l, dash, h] if dash.is_punct(Punct::Minus) => {
                (std::slice::from_ref(l), std::slice::from_ref(h), Some(*ptr))
            }
            _ => (*range, *range, Some(*ptr)),
        },
        [a, b] => (*a, *b, None),
        [a] => (*a, *a, None),
        _ => return bad(cx),
    };
    let ptr = match ptr {
        None => 0,
        Some(ts) => match memory(ts).and_then(|a| reg(cx, a)) {
            Some(r) => r,
            None => return bad(cx),
        },
    };
    let (Some(lo), Some(hi)) = (reg(cx, low), reg(cx, high)) else {
        return bad(cx);
    };
    if hi < lo || hi - lo >= 7 || m == "pop" && lo == 0 {
        return bad(cx);
    }
    let op = if m == "push" {
        0xd080 | (hi << 9)
    } else {
        0x9080 | ((lo - 1) << 9)
    };
    single(op | ((hi - lo + 1) << 3) | ptr)
}

fn multiply(cx: &mut AsmCtx<'_>, m: &str, args: &[&[Token]], span: Span) -> Encoding {
    let (name, sign) = m.split_once('.').unwrap_or((m, "ss"));
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, span, m);
    let [a, b, rest @ ..] = args else {
        return bad(cx);
    };
    let (Some(ra), Some(rb)) = (reg(cx, a), reg(cx, b)) else {
        return bad(cx);
    };
    let base = match sign {
        "ss" => 0xf100,
        "us" => 0xf000,
        _ => return bad(cx),
    } | (ra << 9)
        | rb;
    match (name, rest) {
        ("mul", []) => single(base | 8),
        ("mac" | "muls", [n]) => {
            let e = expr_of(cx, immediate(n), span)?;
            let mut v = word(base | 0x80);
            field(
                &mut v,
                0,
                e,
                FixupKind::data(2)
                    .with_limits(1, 16)
                    .scatter(|w, x| w | ((x as u64 & 15) << 3)),
                span,
            );
            Some(vec![v])
        }
        _ => bad(cx),
    }
}

fn immediate_or_direct(
    cx: &mut AsmCtx<'_>,
    op: u16,
    ra: u16,
    rb: u16,
    ts: &[Token],
    mem: bool,
    span: Span,
) -> Encoding {
    let e = expr_of(cx, ts, span)?;
    let e = words(cx, e);
    let mut variants = vec![];
    // PC with mode 0 or 1 would select the branch decoder.
    if ra == rb && (mem || ra != 7) {
        let mut short = word(op | if mem { 0x1c0 } else { 0x40 });
        field(
            &mut short,
            0,
            e,
            FixupKind::data(2)
                .with_limits(0, 63)
                .scatter(|w, x| w | x as u64),
            span,
        );
        variants.push(short);
    }
    let mode = if op >> 12 == 13 {
        0x118
    } else if mem {
        0x110
    } else {
        0x108
    };
    let mut long = word(op | mode | rb);
    let k = if mem {
        FixupKind::data(2).with_limits(0, 65535)
    } else {
        FixupKind::data(2)
    };
    append(&mut long, e, k, span);
    variants.push(long);
    Some(variants)
}

fn indirect(cx: &mut AsmCtx<'_>, op: u16, ra: u16, ts: &[Token], ds: bool, span: Span) -> Encoding {
    use Punct::{Minus, Plus};
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, span, "indirect address");
    let (r, mode) = match ts {
        [r] if reg(cx, ts).is_some() => (r, 0),
        [r, a, b] if a.is_punct(Plus) && b.is_punct(Plus) => (r, 2),
        [r, a, b] if a.is_punct(Minus) && b.is_punct(Minus) => (r, 1),
        [a, b, r] if a.is_punct(Plus) && b.is_punct(Plus) => (r, 3),
        [r, p, offset @ ..] if p.is_punct(Plus) && reg(cx, std::slice::from_ref(r)) == Some(5) => {
            if ds || ra == 7 {
                return bad(cx);
            }
            let mut v = word(op);
            let e = expr_of(cx, offset, span)?;
            field(
                &mut v,
                0,
                e,
                FixupKind::data(2)
                    .with_limits(0, 63)
                    .scatter(|w, x| w | x as u64),
                span,
            );
            return Some(vec![v]);
        }
        _ if ds => return bad(cx),
        _ => return immediate_or_direct(cx, op, ra, ra, ts, true, span),
    };
    let Some(rb) = reg(cx, std::slice::from_ref(r)) else {
        return bad(cx);
    };
    single(op | 0xc0 | ((ds as u16) << 5) | (mode << 3) | rb)
}

fn alu(cx: &mut AsmCtx<'_>, m: &str, args: &[&[Token]], span: Span) -> Encoding {
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, span, m);
    let code = match m {
        "add" => 0,
        "adc" => 1,
        "sub" => 2,
        "sbc" => 3,
        "cmp" => 4,
        "neg" => 6,
        "xor" => 8,
        "ld" | "load" | "mov" => 9,
        "or" => 10,
        "and" => 11,
        "test" => 12,
        "st" | "store" => 13,
        _ => return bad(cx),
    };
    let [a, b, more @ ..] = args else {
        return bad(cx);
    };
    if let [c] = more
        && let Some(mem) = memory(a)
    {
        if matches!(code, 4 | 6 | 9 | 12 | 13) {
            return bad(cx);
        }
        let (Some(ra), Some(rb)) = (reg(cx, b), reg(cx, c)) else {
            return bad(cx);
        };
        let mut v = word((code << 12) | (ra << 9) | 0x118 | rb);
        let e = expr_of(cx, mem, span)?;
        append(
            &mut v,
            words(cx, e),
            FixupKind::data(2).with_limits(0, 65535),
            span,
        );
        return Some(vec![v]);
    }
    let Some(ra) = reg(cx, a) else { return bad(cx) };
    let op = (code << 12) | (ra << 9);
    let (ds, operand) = match b {
        [d, colon, ts @ ..]
            if colon.is_punct(Punct::Colon)
                && matches!(
                    sole_ident(cx, std::slice::from_ref(d)).as_deref(),
                    Some("ds" | "d")
                ) =>
        {
            (true, ts)
        }
        _ => (false, *b),
    };
    if more.is_empty()
        && let Some(inside) = memory(operand)
    {
        return indirect(cx, op, ra, inside, ds, span);
    }
    if code == 13 || ds {
        return bad(cx);
    }
    if let [r, shift, count @ ..] = operand
        && let Some(rb) = reg(cx, std::slice::from_ref(r))
        && more.is_empty()
    {
        let mode = match sole_ident(cx, std::slice::from_ref(shift)).as_deref() {
            Some("asr") => 0x120,
            Some("lsl") => 0x140,
            Some("lsr") => 0x160,
            Some("rol") => 0x180,
            Some("ror") => 0x1a0,
            _ => return bad(cx),
        };
        let mut v = word(op | mode | rb);
        let e = expr_of(cx, immediate(count), span)?;
        field(
            &mut v,
            0,
            e,
            FixupKind::data(2)
                .with_limits(1, 4)
                .scatter(|w, x| w | (((x - 1) as u64) << 3)),
            span,
        );
        return Some(vec![v]);
    }
    if let Some(rb) = reg(cx, b) {
        if more.is_empty() {
            return single(op | 0x100 | rb);
        }
        if let [c] = more
            && !matches!(code, 4 | 6 | 9 | 12)
            && reg(cx, c).is_none()
        {
            let mem = memory(c);
            return immediate_or_direct(
                cx,
                op,
                ra,
                rb,
                mem.unwrap_or_else(|| immediate(c)),
                mem.is_some(),
                span,
            );
        }
        return bad(cx);
    }
    if !more.is_empty() {
        return bad(cx);
    }
    immediate_or_direct(cx, op, ra, ra, immediate(b), false, span)
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str) -> Encoding {
    let args = operands(i.operands);
    let args = args.as_slice();
    let span = i.span;
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, span, m);
    match (m, args) {
        ("retf", []) => single(0x9a90),
        ("reti", []) => single(0x9a98),
        ("nop", []) => single(0xf165),
        ("break", []) => single(0xf160),
        ("int" | "irq" | "fiq" | "fir_mov", [a]) => {
            let bits = match (m, sole_ident(cx, a).as_deref()) {
                ("int", Some("off")) => 0,
                ("int", Some("irq")) => 1,
                ("int", Some("fiq")) => 2,
                ("fir_mov", Some("on")) => 4,
                ("fir_mov", Some("off")) => 5,
                ("irq", Some("off")) => 8,
                ("irq", Some("on")) => 9,
                ("fiq", Some("off")) => 12,
                ("fiq", Some("on")) => 14,
                _ => return bad(cx),
            };
            single(0xf140 | bits)
        }
        ("int", [a, b])
            if matches!(
                (sole_ident(cx, a).as_deref(), sole_ident(cx, b).as_deref()),
                (Some("irq"), Some("fiq")) | (Some("fiq"), Some("irq"))
            ) =>
        {
            single(0xf143)
        }
        ("call" | "goto", [arg]) => {
            if reg(cx, arg).is_some() {
                return bad(cx);
            }
            let e = expr_of(cx, arg, span)?;
            let mut v = Variant::new(vec![]);
            far(
                &mut v,
                if m == "call" { 0xf040 } else { 0xfe80 },
                words(cx, e),
                span,
            );
            Some(vec![v])
        }
        ("push" | "pop", _) => stack(cx, m, args, span),
        (_, [arg]) if m.starts_with('j') || m.starts_with("lj") => branch(cx, m, arg, span),
        _ if m.starts_with("mul") || m.starts_with("mac") => multiply(cx, m, args, span),
        _ => alu(cx, m, args, span),
    }
}
