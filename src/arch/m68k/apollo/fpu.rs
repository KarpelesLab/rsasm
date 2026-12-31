//! AC68080 FPU bank prefixes, loop counters and format conversions.
use super::super::generic;
use super::{
    Architecture, AsmCtx, Cpu, EaCtx, InsnRequest, M68k, Part, Sz, TokKind, Token, Variant,
    add_prefix, branch, build, encode, number, operand, register_text, vector_reg,
};

pub(super) fn bankable(op: &str) -> bool {
    three_operand(op)
        || matches!(
            op,
            "fmove"
                | "fsmove"
                | "fdmove"
                | "fabs"
                | "fsabs"
                | "fdabs"
                | "fneg"
                | "fsneg"
                | "fdneg"
                | "fint"
                | "fintrz"
                | "fsqrt"
                | "fssqrt"
                | "fdsqrt"
                | "fcmp"
                | "ftst"
        )
}

// The prefix carries two register banks and the XOR of the second FP
// operand and the independent result. Splitting that XOR across the bank
// and low register fields preserves the normal 68881 two-operand opcode.
pub(super) fn fp_number(cx: &AsmCtx<'_>, p: &[Token]) -> Option<u16> {
    let name = register_text(cx, p)?;
    if let Some(s) = name.strip_prefix("fp") {
        return s.parse().ok().filter(|&n| n < 8 && s.len() == 1);
    }
    number(&name, 'e').filter(|&n| n < 24).map(|n| n + 8)
}

fn three_operand(op: &str) -> bool {
    matches!(
        op,
        "fadd"
            | "fsub"
            | "fmul"
            | "fdiv"
            | "fsadd"
            | "fssub"
            | "fsmul"
            | "fsdiv"
            | "fdadd"
            | "fdsub"
            | "fdmul"
            | "fddiv"
            | "fsglmul"
            | "fsgldiv"
    )
}

pub(super) fn floating(
    arch: &M68k,
    cx: &mut AsmCtx<'_>,
    op: &str,
    size: &str,
    req: &InsnRequest<'_>,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let mut prefix = 0x7100;
    let (pieces, len) = match parts {
        [_, second, dst] if three_operand(op) => {
            let delta = fp_number(cx, second)? ^ fp_number(cx, dst)?;
            prefix |= ((delta & 7) << 9) | ((delta >> 3) << 4);
            (&parts[..2], req.operands.len().checked_sub(dst.len() + 1)?)
        }
        [_] | [_, _] => (parts, req.operands.len()),
        _ => return None,
    };
    let mut tokens = req.operands[..len].to_vec();
    let mov = matches!(op, "fmove" | "fsmove" | "fdmove");
    let fp_format = matches!(size, "" | "x");
    let fp_src = fp_number(cx, pieces[0]);
    let fp_dst = pieces.get(1).and_then(|p| fp_number(cx, p));
    if mov && !fp_format && fp_src.is_some_and(|n| n >= 8) && fp_dst.is_some_and(|n| n >= 8) {
        return None;
    }
    for (i, p) in pieces.iter().enumerate() {
        let Some(name) = register_text(cx, p) else {
            continue;
        };
        let Some(n) = number(&name, 'e') else {
            continue;
        };
        if n >= 24 {
            return None;
        }
        let bank = 1 + (n >> 3);
        if i == 0 {
            prefix |= bank << 2;
            if pieces.len() == 1 && op != "ftst" {
                prefix |= bank;
            }
        } else {
            prefix |= bank;
        }
        // With a non-extended format, E can instead select the banked
        // data register in the effective address of an FP operation.
        let as_fp = fp_format
            || if i == 0 {
                mov && fp_dst.is_none()
            } else {
                !mov || fp_src.is_none()
            };
        let reg = if as_fp { "fp" } else { "d" };
        let original = p.last()?;
        let pos = req
            .operands
            .iter()
            .position(|t| std::ptr::eq(t, original))?;
        tokens[pos].kind = TokKind::Ident(cx.interner.intern(&format!("{reg}{}", n & 7)));
    }
    // Do not recurse if no E register or third operand was rewritten.
    if parts.len() < 3 && prefix == 0x7100 {
        return None;
    }
    let mnemonic = if size.is_empty() {
        let ext = if fp_src.is_some() { "x" } else { "w" };
        cx.interner.intern(&format!("{op}.{ext}"))
    } else {
        req.mnemonic
    };
    let mut out = arch.assemble(
        cx,
        &InsnRequest {
            mnemonic,
            operands: &tokens,
            ..*req
        },
    )?;
    for v in &mut out {
        add_prefix(v, prefix);
    }
    Some(out)
}

pub(super) fn decrement(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    req: &InsnRequest<'_>,
) -> Option<Vec<Variant>> {
    if !matches!(size, "" | "w" | "l") {
        return None;
    }
    let stem = if op == "fdbra" { "fdbf" } else { op };
    let mut out = generic::assemble(cx, cpu, stem, generic::forms(stem)?, req)?;
    for v in &mut out {
        v.fixups.first_mut()?.kind = branch::counter_kind(size == "l");
    }
    Some(out)
}

// PRM pp. 89-90. An E register can take either role. FLOADI and FSTOREI
// select a direction when neither spelling tells us which operand is FP.
pub(super) fn transfer(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let [src, dst] = parts else { return None };
    let round = match op {
        "fmoverz" => 1,
        "fmoveurz" => 3,
        _ => 0,
    };
    let format = match size {
        "b" => 6,
        "" | "w" => 4,
        "l" => 0,
        "s" if round == 0 => 1,
        "d" if round == 0 => 5,
        "x" if round == 0 => 2,
        _ => return None,
    };
    let load = op == "floadi";
    let (fp, data) = if load { (dst, src) } else { (src, dst) };
    let fp = fp_number(cx, fp)?;
    let (bank, ea) = if let Some(n) = vector_reg(cx, data) {
        if matches!(op, "floadi" | "fstorei") && (fp < 8 || n < 8) {
            return None;
        }
        (
            n >> 3,
            Part::low(vec![encode::Alt::field(0, (n & 7) as u8)]),
        )
    } else if round != 0 {
        if register_text(cx, data).is_some_and(|s| number(&s, 'e').is_some()) {
            return None;
        }
        let (addr, bank) = operand::apollo(cx, data)?;
        if bank || !addr.brace.is_empty() || encode::class(&addr) & encode::MEM_ALT == 0 {
            return None;
        }
        let ecx = EaCtx {
            cpu,
            size: Sz::L,
            float: None,
        };
        (0, Part::low(encode::ea(cx, &addr, ecx)?))
    } else {
        return None;
    };
    let ext = (if load { 0x4000 } else { 0x6000 }) | (format << 10) | ((fp & 7) << 7) | round;
    let first = 0xf000 | (cx.state.private as u16) << 9;
    let mut out = build(first, vec![Part::fixed(ext.to_be_bytes().to_vec()), ea]);
    let banks = if load {
        bank << 2 | (fp >> 3)
    } else {
        (fp >> 3) << 2 | bank
    };
    if banks != 0 {
        for v in &mut out {
            add_prefix(v, 0x7100 | banks);
        }
    }
    Some(out)
}

// Apollo PRM pp. 92–100. The unary operations select their function in
// the field that would otherwise name the second input.
pub(super) fn native_opcode(op: &str, operands: usize) -> Option<u16> {
    Some(match (op, operands) {
        ("fadd", 3) => 0x08,
        ("fsub", 3) => 0x09,
        ("fmul", 3) => 0x0b,
        ("fdiv", 3) => 0x0c,
        ("fsqrt", 2) => 0x000f,
        ("fneg", 2) => 0x100f,
        ("fabs", 2) => 0x200f,
        ("fcmp", 2) => 0x300f,
        _ => return None,
    })
}

pub(super) fn native(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    code: u16,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    use super::super::float::Float;
    let (src, b, d) = match parts {
        [src, dst] => (src, 0, fp_number(cx, dst)?),
        [src, b, dst] => (src, fp_number(cx, b)?, fp_number(cx, dst)?),
        _ => return None,
    };
    let (mut first, second) = super::vector_words(6, b, d, code);
    if matches!(size, "" | "x") {
        // R=1. The mode/register field names an FP or E register.
        first |= fp_number(cx, src)?;
        return Some(build(
            first,
            vec![Part::fixed((second | 0x80).to_be_bytes().to_vec())],
        ));
    }
    // R=0. The source is a vector EA, using bit 8 for a B base or
    // the high bit of the data register number.
    let (format, float) = match size {
        "l" => (0, None),
        "s" => (1, Some(Float::Single)),
        "d" => (2, Some(Float::Double)),
        _ => return None,
    };
    let ext = Part::fixed((second | format << 5).to_be_bytes().to_vec());
    if let Some(n) = vector_reg(cx, src) {
        first |= (n >> 4) << 8 | (n & 15);
        return Some(build(first, vec![ext]));
    }
    if register_text(cx, src)
        .is_some_and(|s| ['e', 'd', 'b'].iter().any(|p| number(&s, *p).is_some()))
    {
        return None;
    }
    let (ea, bank) = operand::apollo(cx, src)?;
    if !ea.brace.is_empty()
        || (encode::class(&ea) & encode::DATA == 0 && !matches!(ea.mode, super::Mode::FImm(..)))
    {
        return None;
    }
    first |= u16::from(bank) << 8;
    let ctx = EaCtx {
        cpu,
        size: Sz::L,
        float,
    };
    Some(build(
        first,
        vec![ext, Part::low(encode::ea(cx, &ea, ctx)?)],
    ))
}
