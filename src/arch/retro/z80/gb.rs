//! Sharp SM83 (Game Boy). The primary and CB maps in Pan Docs describe
//! both the additions and the slots reassigned from Z80 meanings.

use super::*;
use crate::expr::{BinOp, ExprKind};
use crate::lexer::TokKind;

pub(crate) fn is_mnemonic(m: &str) -> bool {
    matches!(m, "ldh" | "ldhl" | "ldio" | "swap" | "stop")
        || (super::is_mnemonic(m)
            && !matches!(
                m,
                "ex" | "exx"
                    | "im"
                    | "djnz"
                    | "in"
                    | "out"
                    | "neg"
                    | "rrd"
                    | "rld"
                    | "retn"
                    | "sll"
                    | "sli"
                    | "sl1"
                    | "ldir"
                    | "lddr"
                    | "cpi"
                    | "cpd"
                    | "cpir"
                    | "cpdr"
                    | "ini"
                    | "ind"
                    | "inir"
                    | "indr"
                    | "outi"
                    | "outd"
                    | "otir"
                    | "otdr"
            ))
}

fn is_name(cx: &AsmCtx<'_>, tokens: &[Token], name: &str) -> bool {
    common::sole_ident(cx, tokens).as_deref() == Some(name)
}

pub(crate) fn assemble(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    m: &str,
) -> Option<Vec<Variant>> {
    let span = insn.span;
    if !is_mnemonic(m) {
        return common::unknown(cx, insn.mnemonic_span, "GBZ80", m);
    }
    if m == "stop" {
        let mut enc = Enc::op(&[0x10]);
        if insn.operands.is_empty() {
            enc.byte(0);
        } else {
            enc.imm8(common::expr_of(cx, insn.operands, span)?, span);
        }
        return enc.done();
    }
    if m == "reti" {
        if !insn.operands.is_empty() {
            return common::bad_operands(cx, span, m);
        }
        return Enc::op(&[0xd9]).done();
    }
    if m == "jp" && is_name(cx, insn.operands, "hl") {
        return Enc::op(&[0xe9]).done();
    }

    // RGBDS uses square brackets. Only change complete memory operands.
    let mut operands = insn.operands.to_vec();
    let mut pos = 0;
    for part in common::operands(insn.operands) {
        if let [l, .., r] = part
            && l.is_punct(Punct::LBracket)
            && r.is_punct(Punct::RBracket)
        {
            operands[pos].kind = TokKind::Punct(Punct::LParen);
            operands[pos + part.len() - 1].kind = TokKind::Punct(Punct::RParen);
        }
        pos += part.len() + 1;
    }
    let insn = &InsnRequest {
        operands: &operands,
        ..*insn
    };
    let parts = common::operands(&operands);
    if let [dst, src] = parts.as_slice() {
        if (m == "add" || m == "ldhl") && is_name(cx, dst, "sp") {
            return sp_offset(cx, if m == "add" { 0xe8 } else { 0xf8 }, src, span);
        }
        if m == "ld"
            && is_name(cx, dst, "hl")
            && let [reg, off @ ..] = *src
            && is_name(cx, std::slice::from_ref(reg), "sp")
            && off
                .first()
                .is_some_and(|t| t.is_punct(Punct::Plus) || t.is_punct(Punct::Minus))
        {
            return sp_offset(cx, 0xf8, off, span);
        }
        if matches!(m, "ld" | "ldi" | "ldd" | "ldh" | "ldio") {
            for (mem, reg, load) in [(*src, *dst, true), (*dst, *src, false)] {
                if !common::parenthesised(mem) || !is_name(cx, reg, "a") {
                    continue;
                }
                let inner = common::inside_parens(mem);
                let auto = match (m, inner) {
                    ("ldi", _) if is_name(cx, inner, "hl") => Some(false),
                    ("ldd", _) if is_name(cx, inner, "hl") => Some(true),
                    ("ld", _) if is_name(cx, inner, "hli") => Some(false),
                    ("ld", _) if is_name(cx, inner, "hld") => Some(true),
                    ("ld", [r, sign])
                        if is_name(cx, std::slice::from_ref(r), "hl")
                            && (sign.is_punct(Punct::Plus) || sign.is_punct(Punct::Minus)) =>
                    {
                        Some(sign.is_punct(Punct::Minus))
                    }
                    _ => None,
                };
                if let Some(dec) = auto {
                    let op = 0x22 | u8::from(dec) << 4 | u8::from(load) << 3;
                    return Enc::op(&[op]).done();
                }
                // C is an offset into the $ff00 page, also written ($ff00+C).
                if matches!(m, "ld" | "ldh" | "ldio")
                    && (is_name(cx, inner, "c") || is_high_c(cx, inner, span)?)
                {
                    return Enc::op(&[if load { 0xf2 } else { 0xe2 }]).done();
                }
            }
        }
    }
    if matches!(m, "ldi" | "ldd" | "ldhl") {
        return common::bad_operands(cx, span, m);
    }
    if m == "swap" {
        let args = parse_args(cx, insn)?;
        if let [a] = args.as_slice()
            && let Some(slot) = slot_of(a)
            && slot.prefix().is_none()
            && slot.half.is_none()
        {
            return Enc::op(&[PREFIX_CB, 0x30 | slot.field]).done();
        }
        return common::bad_operands(cx, span, m);
    }
    if matches!(m, "ld" | "ldh" | "ldio") {
        let args = parse_args(cx, insn)?;
        if let [d, s] = args.as_slice() {
            for (mem, reg, load) in [(s, d, true), (d, s, false)] {
                let Some(Mem::Addr(e)) = &mem.mem else {
                    continue;
                };
                let mut enc = Enc::new();
                if m == "ld" {
                    enc.byte(if reg.is("a") {
                        if load { 0xfa } else { 0xea }
                    } else if reg.is("sp") && !load {
                        0x08
                    } else {
                        return common::bad_operands(cx, span, m);
                    });
                    enc.imm16(*e, mem.span);
                } else if reg.is("a") {
                    enc.byte(if load { 0xf0 } else { 0xe0 });
                    let e = if cx.address_now(*e).is_some_and(|v| (0..=255).contains(&v)) {
                        *e
                    } else {
                        let base = cx.exprs.alloc(ExprKind::Int(0xff00), mem.span);
                        cx.exprs
                            .alloc(ExprKind::Binary(BinOp::Sub, *e, base), mem.span)
                    };
                    enc.addr8(e, mem.span);
                } else {
                    return common::bad_operands(cx, span, m);
                }
                return enc.done();
            }
        }
        if m != "ld" {
            return common::bad_operands(cx, span, m);
        }
    }

    // The remaining forms agree with the Z80, excluding its three extension
    // pages and conditional transfers testing the sign or parity flags.
    let result = super::assemble_common(cx, insn, m, false)?;
    if result.iter().any(|v| {
        matches!(
            v.bytes[0],
            0xdd | 0xed
                | 0xfd
                | 0xe0
                | 0xe2
                | 0xe4
                | 0xe8
                | 0xea
                | 0xec
                | 0xf0
                | 0xf2
                | 0xf4
                | 0xf8
                | 0xfa
                | 0xfc
        )
    }) {
        return common::bad_operands(cx, span, m);
    }
    Some(result)
}

fn sp_offset(cx: &mut AsmCtx<'_>, op: u8, tokens: &[Token], span: Span) -> Option<Vec<Variant>> {
    let mut enc = Enc::op(&[op]);
    enc.disp8(common::expr_of(cx, tokens, span)?, span);
    enc.done()
}

fn is_high_c(cx: &mut AsmCtx<'_>, tokens: &[Token], span: Span) -> Option<bool> {
    if let [base @ .., plus, reg] = tokens
        && plus.is_punct(Punct::Plus)
        && is_name(cx, std::slice::from_ref(reg), "c")
    {
        let e = common::expr_of(cx, base, span)?;
        return Some(cx.constant(e) == Some(0xff00));
    }
    Some(false)
}
