//! AC68080 longword MAC and data transfers. On core 12898 these opcodes
//! have their own two-bit register extensions in place of a BANK prefix.
use super::{
    AsmCtx, Cpu, EaCtx, Part, Punct, Sz, Token, Variant, build, encode, number, operand,
    register_text, vector_reg,
};

fn data_reg(n: u16) -> u16 {
    ((n & 7) << 12) | ((n >> 3) << 6)
}

// The PRM's <nea> extends only data-register direct. It has no B bases.
fn address(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    size: Sz,
    ea: &[Token],
    allowed: u16,
) -> Option<(u16, Part)> {
    if let Some(n) = vector_reg(cx, ea) {
        if allowed & encode::DN == 0 {
            return None;
        }
        let alts = vec![encode::Alt::field(0, (n & 7) as u8)];
        return Some(((n >> 3) << 8, Part::low(alts)));
    }
    // An invalid register must not silently become a symbol reference.
    if register_text(cx, ea)
        .is_some_and(|s| ['e', 'd', 'b'].iter().any(|p| number(&s, *p).is_some()))
    {
        return None;
    }
    let (operand, b_base) = operand::apollo(cx, ea)?;
    if b_base || !operand.brace.is_empty() || encode::class(&operand) & allowed == 0 {
        return None;
    }
    let ctx = EaCtx {
        cpu,
        size,
        float: None,
    };
    Some((0, Part::low(encode::ea(cx, &operand, ctx)?)))
}

fn words(opcode: u16, ext: u16, ea: Part) -> Vec<Variant> {
    build(opcode, vec![Part::fixed(ext.to_be_bytes().to_vec()), ea])
}

// AC68080 PRM pp. 25–26. A single update writes its accumulator
// number in both fields. A dual update needs different accumulators.
pub(super) fn mac(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    if !matches!(size, "" | "l") {
        return None;
    }
    let acc = |p: &[Token]| match register_text(cx, p)?.as_ref() {
        "acc0" => Some(0u16),
        "acc1" => Some(1u16),
        _ => None,
    };
    let (src, reg, ty, a, b) = match (op, parts) {
        ("maac" | "msac", [src, reg, dst]) => {
            let a = acc(dst)?;
            (src, reg, if op == "maac" { 0 } else { 3 }, a, a)
        }
        ("maaac" | "masac" | "mssac", [src, reg, a, b]) => {
            let (a, b) = (acc(a)?, acc(b)?);
            if a == b {
                return None;
            }
            let ty = match op {
                "maaac" => 0,
                "masac" => 1,
                _ => 3,
            };
            (src, reg, ty, a, b)
        }
        _ => return None,
    };
    let (reg, scale) = match *reg {
        [head @ .., t] if t.is_punct(Punct::Shl) => (head, 1),
        [head @ .., t] if t.is_punct(Punct::Shr) => (head, 3),
        p => (p, 0),
    };
    let dst = vector_reg(cx, reg)?;
    let (bank, ea) = address(cx, cpu, Sz::L, src, encode::ALL)?;
    let ext = data_reg(dst) | ty << 10 | bank | 0x20 | b << 4 | scale << 2 | a;
    Some(words(0x4c00, ext, ea))
}

fn pair(cx: &AsmCtx<'_>, p: &[Token]) -> Option<(u16, u16)> {
    let i = p.iter().position(|t| t.is_punct(Punct::Colon))?;
    Some((vector_reg(cx, &p[..i])?, vector_reg(cx, &p[i + 1..])?))
}

// The pair operations transfer two elements to or from memory, without
// requiring adjacent registers. MOVE2 uses the p. 30 layout (core 12898).
fn pair_move(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: Sz,
    src: &[Token],
    dst: &[Token],
) -> Option<Vec<Variant>> {
    let (addr, b, c, dir, class) = if let Some((b, c)) = pair(cx, dst) {
        (src, b, c, 0, encode::MEM_ALT | encode::PCREL)
    } else {
        let (b, c) = pair(cx, src)?;
        (dst, b, c, 0x800, encode::MEM_ALT)
    };
    let ext = match op {
        "move2" => data_reg(b) | dir | 0x400 | ((c >> 3) << 4) | (c & 7),
        "movz2" if dir == 0 && b < 8 && c < 8 => b << 12 | c << 6 | 0x12,
        _ => return None,
    };
    let (_, ea) = address(cx, cpu, size, addr, class)?;
    Some(words(0x0e00 | size.bits() << 6, ext, ea))
}

pub(super) fn transfer(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let [src, dst] = parts else { return None };
    let size = match size {
        "b" if op != "moveh" => Sz::B,
        "" | "w" => Sz::W,
        "l" if op == "move2" => Sz::L,
        _ => return None,
    };
    let code = match op {
        "moveh" => 0x13,
        "movs" => 0x14,
        "movz" => 0x16,
        _ => return pair_move(cx, cpu, op, size, src, dst),
    };
    let (addr, reg, dir, allowed) = if let Some(reg) = vector_reg(cx, dst) {
        (src, reg, 0, encode::ALL)
    } else {
        (dst, vector_reg(cx, src)?, 0x800, encode::ALTERABLE)
    };
    let (bank, ea) = address(cx, cpu, size, addr, allowed)?;
    let ext = data_reg(reg) | dir | bank | code;
    Some(words(0x0e00 | size.bits() << 6, ext, ea))
}
