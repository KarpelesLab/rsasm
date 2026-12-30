//! Jaguar Technical Reference Manual rev 8, Tom GPU and Jerry DSP.
//! Both cores use six opcode bits and two five-bit operand fields.
use super::*;

fn reg(cx: &AsmCtx<'_>, ts: &[Token]) -> Option<u8> {
    reg_num(&sole_ident(cx, ts)?, 31)
}
fn word(op: u8, src: u8, dst: u8) -> Variant {
    let bits = (op as u16) << 10 | (src as u16) << 5 | dst as u16;
    Variant::new(bits.to_be_bytes().to_vec())
}
fn condition(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u8> {
    let n = sole_ident(cx, arg)?;
    Some(match n.as_str() {
        "t" | "always" => 0,
        "nz" | "ne" => 1,
        "z" | "eq" => 2,
        "nc" | "cc" => 4,
        "nc_nz" | "cc_nz" => 5,
        "nc_z" | "cc_z" => 6,
        "c" | "cs" => 8,
        "c_nz" | "cs_nz" => 9,
        "c_z" | "cs_z" => 10,
        "nn" | "pl" => 20,
        "nn_nz" => 21,
        "nn_z" => 22,
        "n" | "mi" => 24,
        "n_nz" => 25,
        "n_z" => 26,
        "f" | "never" => 31,
        _ => return None,
    })
}
fn indirect(arg: &[Token]) -> Option<&[Token]> {
    match arg {
        [a, inside @ .., b] if a.is_punct(Punct::LParen) && b.is_punct(Punct::RParen) => {
            Some(inside)
        }
        _ => None,
    }
}
fn quick(
    v: &mut Variant,
    cx: &mut AsmCtx<'_>,
    i: &InsnRequest<'_>,
    op: u8,
    arg: &[Token],
) -> Option<()> {
    if reg(cx, arg).is_some() {
        cx.error(i.span, "expected an immediate");
        return None;
    }
    let e = expr_of(cx, immediate(arg), i.span)?;
    let k = FixupKind::data(2);
    let kind = match op {
        13..=15 | 35 => k.with_limits(0, 31),
        31 => k.with_limits(-16, 15),
        _ => k.with_limits(1, 32),
    }
    .scatter(if op == 24 {
        |w, x| w | (((32 - x) as u64 & 31) << 5)
    } else {
        |w, x| w | ((x as u64 & 31) << 5)
    });
    field(v, 0, e, kind, span_of(arg, i.span));
    Some(())
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str, dsp: bool) -> Encoding {
    let args = operands(i.operands);
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, i.span, m);
    if m == "nop" && args.is_empty() {
        return Some(vec![word(57, 0, 0)]);
    }
    if matches!(m, "jr" | "jump") {
        let (cc, target) = match args.as_slice() {
            [cc, t] => (Some(*cc), *t),
            [t] => (None, *t),
            _ => return bad(cx),
        };
        let mut v = if m == "jump" {
            let Some(r) = indirect(target).and_then(|ts| reg(cx, ts)) else {
                return bad(cx);
            };
            word(52, r, 0)
        } else {
            if reg(cx, target).is_some() {
                return bad(cx);
            }
            let mut v = word(53, 0, 0);
            let e = expr_of(cx, target, i.span)?;
            let kind = FixupKind::pcrel(2, 2)
                .with_field(6, 2)
                .scatter(|w, x| w | (((x as u64 >> 1) & 31) << 5));
            field(&mut v, 0, e, kind, span_of(target, i.span));
            v
        };
        if let Some(cc) = cc {
            if let Some(c) = condition(cx, cc) {
                v.bytes[1] |= c
            } else {
                let e = expr_of(cx, cc, i.span)?;
                field(
                    &mut v,
                    0,
                    e,
                    FixupKind::data(2)
                        .with_limits(0, 31)
                        .scatter(|w, x| w | x as u64),
                    span_of(cc, i.span),
                );
            }
        }
        return Some(vec![v]);
    }
    if let [dst] = args.as_slice() {
        let Some(rd) = reg(cx, dst) else {
            return bad(cx);
        };
        let op = match m {
            "neg" => 8,
            "not" => 12,
            "resmac" => 19,
            "abs" => 22,
            "sat8" if !dsp => 32,
            "sat16" if !dsp => 33,
            "sat24" if !dsp => 62,
            "pack" | "unpack" if !dsp => 63,
            "sat16s" if dsp => 33,
            "sat32s" if dsp => 42,
            "mirror" if dsp => 48,
            _ => return bad(cx),
        };
        return Some(vec![word(op, u8::from(m == "unpack"), rd)]);
    }
    let &[mut src, mut dst] = args.as_slice() else {
        return bad(cx);
    };
    let store = m.starts_with("store");
    if store {
        std::mem::swap(&mut src, &mut dst)
    }
    let Some(rd) = reg(cx, dst) else {
        return bad(cx);
    };
    let v = match m {
        "movei" => {
            if reg(cx, src).is_some() {
                return bad(cx);
            }
            let mut v = word(38, 0, rd);
            let e = expr_of(cx, immediate(src), i.span)?;
            // Low halfword comes first. Bytes within each halfword are big-endian.
            append(
                &mut v,
                e,
                FixupKind::data(4).scatter(|_, x| (x as u32).rotate_left(16) as u64),
                i.span,
            );
            v
        }
        "move" if sole_ident(cx, src).as_deref() == Some("pc") => word(51, 0, rd),
        "load" | "loadb" | "loadw" | "loadp" | "store" | "storeb" | "storew" | "storep" => {
            let Some([base, rest @ ..]) = indirect(src) else {
                return bad(cx);
            };
            let Some(rb) = reg(cx, std::slice::from_ref(base)) else {
                return bad(cx);
            };
            if rest.is_empty() {
                let op = match m {
                    "loadb" | "storeb" => 39,
                    "loadw" | "storew" => 40,
                    "load" | "store" => 41,
                    _ if !dsp => 42,
                    _ => return bad(cx),
                };
                word(if store { op + 6 } else { op }, rb, rd)
            } else {
                let [plus, idx @ ..] = rest else {
                    return bad(cx);
                };
                if !matches!(rb, 14 | 15)
                    || !plus.is_punct(Punct::Plus)
                    || !matches!(m, "load" | "store")
                {
                    return bad(cx);
                }
                if let Some(r) = reg(cx, idx) {
                    word((if store { 60 } else { 58 }) + (rb - 14), r, rd)
                } else {
                    let op = (if store { 49 } else { 43 }) + (rb - 14);
                    let mut v = word(op, 0, rd);
                    quick(&mut v, cx, i, op, idx)?;
                    v
                }
            }
        }
        _ => {
            let op = match m {
                "add" => 0,
                "addc" => 1,
                "addq" => 2,
                "addqt" => 3,
                "sub" => 4,
                "subc" => 5,
                "subq" => 6,
                "subqt" => 7,
                "and" => 9,
                "or" => 10,
                "xor" => 11,
                "btst" => 13,
                "bset" => 14,
                "bclr" => 15,
                "mult" => 16,
                "imult" => 17,
                "imultn" => 18,
                "imacn" => 20,
                "div" => 21,
                "sh" => 23,
                "shlq" => 24,
                "shrq" => 25,
                "sha" => 26,
                "sharq" => 27,
                "ror" => 28,
                "rorq" => 29,
                "cmp" => 30,
                "cmpq" => 31,
                "subqmod" if dsp => 32,
                "move" => 34,
                "moveq" => 35,
                "moveta" => 36,
                "movefa" => 37,
                "mmult" => 54,
                "mtoi" => 55,
                "normi" => 56,
                "addqmod" if dsp => 63,
                _ => return bad(cx),
            };
            if matches!(
                op,
                2 | 3 | 6 | 7 | 13..=15 | 24 | 25 | 27 | 29 | 31 | 32 | 35 | 63
            ) {
                let mut v = word(op, 0, rd);
                quick(&mut v, cx, i, op, src)?;
                v
            } else {
                let Some(rs) = reg(cx, src) else {
                    return bad(cx);
                };
                word(op, rs, rd)
            }
        }
    };
    Some(vec![v])
}
