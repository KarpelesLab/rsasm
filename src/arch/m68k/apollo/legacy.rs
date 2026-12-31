//! Earlier Apollo scalar forms supported by vasm 2.0f. Current hardware
//! has a narrower B-register instruction set (AC68080 PRM p. 7).
use super::{
    AsmCtx, Cpu, EaCtx, LEGACY_B, Mode, Part, Punct, Sz, Token, Variant, build, encode, general,
    number, operand, register_text,
};

// In Motorola syntax (b1) would otherwise silently become a reference
// to a symbol named b1. In GNU syntax also recognize %b1@.
pub(super) fn b_base(cx: &AsmCtx<'_>, tokens: &[Token]) -> bool {
    if tokens.first().is_some_and(|t| t.is_punct(Punct::Hash)) {
        return false;
    }
    let b = |p| register_text(cx, p).is_some_and(|s| number(&s, 'b').is_some_and(|n| n < 8));
    if tokens.get(2).is_some_and(|t| t.is_punct(Punct::At)) && b(&tokens[..2]) {
        return true;
    }
    tokens.iter().enumerate().any(|(i, tok)| {
        if ![Punct::LParen, Punct::LBracket, Punct::Comma]
            .iter()
            .any(|p| tok.is_punct(*p))
        {
            return false;
        }
        let rest = &tokens[i + 1..];
        let n = if rest.first().is_some_and(|t| t.is_punct(Punct::Percent)) {
            2
        } else {
            1
        };
        rest.get(..n).is_some_and(b)
            && rest.get(n).is_some_and(|t| {
                t.is_punct(Punct::RParen) || t.is_punct(Punct::RBracket) || t.is_punct(Punct::Comma)
            })
    })
}

pub(super) fn address_arithmetic(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    if !cpu.has(LEGACY_B) || !matches!(size, "" | "l") {
        return None;
    }
    let [src, dst] = parts else { return None };
    let (source, bs) = operand::apollo(cx, src)?;
    let (dest, bd) = operand::apollo(cx, dst)?;
    let Mode::AReg(d) = dest.mode else {
        return None;
    };
    if !source.brace.is_empty() || !dest.brace.is_empty() {
        return None;
    }
    let (from_ea, from_b, to_a) = match op {
        "adda" => (0x7140, 0x71e0, 0x71e8),
        "suba" => (0x7100, 0x71c0, 0x71c8),
        "cmpa" => (0x7180, 0x71d8, 0x71f8),
        _ => return None,
    };
    let reg = u16::from(d) << 9;
    if bs {
        let Mode::AReg(s) = source.mode else {
            return None;
        };
        let base = if bd { from_b } else { to_a };
        return Some(build(base | reg | u16::from(s), vec![]));
    }
    if !bd || encode::class(&source) & encode::ALL == 0 {
        return None;
    }
    let ctx = EaCtx {
        cpu,
        size: Sz::L,
        float: None,
    };
    Some(build(
        from_ea | reg,
        vec![Part::low(encode::ea(cx, &source, ctx)?)],
    ))
}

pub(super) fn alu(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let [src, dst] = parts else { return None };
    let (src, bs) = operand::apollo(cx, src)?;
    let (dst, bd) = operand::apollo(cx, dst)?;
    if (!bs && !bd && matches!(op, "add" | "sub" | "cmp" | "and" | "or" | "eor"))
        || !src.brace.is_empty()
        || !dst.brace.is_empty()
        || (bs && matches!(src.mode, Mode::PreDec(_)))
        || (bd && matches!(dst.mode, Mode::PreDec(_)))
    {
        return None;
    }
    let long_only =
        !cpu.has(LEGACY_B) && matches!(op, "add" | "sub" | "cmp" | "and" | "or" | "eor");
    let code = match op {
        "moves" if cpu.has(LEGACY_B) => 0,
        "abs" => 1,
        "min" => 2,
        "max" => 3,
        "or" => 4,
        "eor" => 5,
        "and" => 6,
        "andn" if cpu.has(LEGACY_B) || !(bs || bd) => 7,
        "add" => 8,
        "sub" => 9,
        "cmp" => 10,
        "movex" => 16,
        _ => return None,
    };
    // ADD/SUB/CMP from Bn to Dn have a short longword form.
    if bs
        && matches!(size, "" | "l")
        && let (Mode::AReg(s), Mode::DReg(d)) = (&src.mode, &dst.mode)
        && let Some(base) = match op {
            "add" => Some(0x71f0),
            "sub" => Some(0x71d0),
            "cmp" => Some(0xc180),
            _ => None,
        }
    {
        return Some(build(base | u16::from(*d) << 9 | u16::from(*s), vec![]));
    }
    let size = match size {
        "l" => Sz::L,
        "w" | "" if !long_only => Sz::W,
        "b" if !long_only && op != "movex" => Sz::B,
        _ => return None,
    };
    // The extension's bits 8 and 7 select the B bank for the EA and
    // register respectively. Bit 11 reverses the transfer direction.
    let (ea, ext) = if let Some(reg) = general(&dst) {
        if encode::class(&src) & encode::ALL == 0 {
            return None;
        }
        (&src, reg << 12 | u16::from(bs) << 8 | u16::from(bd) << 7)
    } else if !long_only && encode::class(&dst) & encode::MEM_ALT != 0 {
        let reg = general(&src)?;
        (
            &dst,
            reg << 12 | 0x800 | u16::from(bd) << 8 | u16::from(bs) << 7,
        )
    } else {
        return None;
    };
    let ecx = EaCtx {
        cpu,
        size,
        float: None,
    };
    Some(build(
        0x0e00 | size.bits() << 6,
        vec![
            Part::fixed((ext | code).to_be_bytes().to_vec()),
            Part::low(encode::ea(cx, ea, ecx)?),
        ],
    ))
}
