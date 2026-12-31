//! AC68080 longword MAC and data transfers. On core 12898 these opcodes
//! have their own two-bit register extensions in place of a BANK prefix.
use super::{
    AsmCtx, Cpu, EaCtx, InsnRequest, Operand, Part, Place, Punct, Sz, Token, Variant, build,
    encode, number, operand, register_text, vector_reg,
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
    let operand = unbanked(cx, ea)?;
    if encode::class(&operand) & allowed == 0 {
        return None;
    }
    let ctx = EaCtx {
        cpu,
        size,
        float: None,
    };
    Some((0, Part::low(encode::ea(cx, &operand, ctx)?)))
}

fn unbanked(cx: &mut AsmCtx<'_>, ea: &[Token]) -> Option<Operand> {
    // An invalid register must not silently become a symbol reference.
    if register_text(cx, ea)
        .is_some_and(|s| ['e', 'd', 'b'].iter().any(|p| number(&s, *p).is_some()))
    {
        return None;
    }
    let (operand, b_base) = operand::apollo(cx, ea)?;
    (!b_base && operand.brace.is_empty()).then_some(operand)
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

// AC68080 PRM pp. 22 and 45. The high product or remainder has a
// contiguous five-bit field. The low product or quotient uses bits
// 14..12 and 7..6, just as the MAC multiplier does.
pub(super) fn mul_div(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    kind: super::insn::Kind,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    use super::insn::Kind::{DivL, MulDiv};
    let (div, signed, wide) = match kind {
        MulDiv(_, div, signed) => (div, signed, true),
        DivL(signed) => (true, signed, false),
        _ => return None,
    };
    let (src, high, low) = match parts {
        [src, dst] => match pair(cx, dst) {
            Some((h, l)) => (src, Some(h), l),
            None => (src, None, vector_reg(cx, dst)?),
        },
        // GNU syntax also accepts a comma between the two results.
        [src, h, l] => (src, Some(vector_reg(cx, h)?), vector_reg(cx, l)?),
        _ => return None,
    };
    // With a single-result division, matching quotient and remainder
    // registers discard the remainder. MUL ignores Dh in this case.
    let size = u16::from(wide && high.is_some()) << 10;
    let high = high.unwrap_or(if div { low } else { 0 });
    let (bank, ea) = address(cx, cpu, Sz::L, src, encode::ALL)?;
    let ext = data_reg(low) | u16::from(signed) << 11 | size | bank | high;
    // Page 45 repeats the DIV opcode in its MUL diagram. The stated
    // 68020 compatibility requires 4c00 for multiply and 4c40 for divide.
    Some(words(if div { 0x4c40 } else { 0x4c00 }, ext, ea))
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
        "b" if !matches!(op, "moveh" | "movex") => Sz::B,
        "" | "w" => Sz::W,
        "l" if matches!(op, "move2" | "movex") => Sz::L,
        _ => return None,
    };
    let code = match op {
        "movex" => 0x10,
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

// Special register moves and MOVEA retain the legacy opcode and BANK.
// This includes moves between an E register and a B register (PRM pp. 27–28).
pub(super) fn nea_move_eligible(cx: &AsmCtx<'_>, parts: &[&[Token]]) -> bool {
    use super::super::reg::{Reg, lookup};
    let gnu = cx.dialect == crate::lexer::Dialect::Gas;
    parts.iter().all(|p| {
        let Some(name) = register_text(cx, p) else {
            return true;
        };
        number(&name, 'b').is_none() && matches!(lookup(&name, gnu), None | Some(Reg::D(_)))
    })
}

pub(super) fn nea_move(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    size: Option<char>,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let [src, dst] = parts else { return None };
    // Page 27 reserves size 2 for a three-byte move.
    let (size, base) = match size {
        Some('b') => (Sz::B, 0x0400),
        Some('w') | None => (Sz::W, 0x1400),
        Some('l') => (Sz::L, 0x3400),
        _ => return None,
    };
    let (a, src) = address(cx, cpu, size, src, encode::DATA)?;
    let (b, dst) = address(cx, cpu, size, dst, encode::DATA_ALT)?;
    two_addresses(0x0ec0, base | a | (b >> 2), src, dst.alts)
}

pub(super) enum Block {
    Clear(Sz),
    Move(u16),
    Count(u16),
}

// AC68080 PRM pp. 18, 32–36. The plain and masked versions encode
// different size numbers. In a counted move the mask is in the first word.
pub(super) fn block_form(op: &str) -> Option<Block> {
    use Block::*;
    Some(match op {
        "clr8" => Clear(Sz::B),
        "clr16" => Clear(Sz::W),
        "clr32" => Clear(Sz::L),
        "move8" => Move(0x4400),
        "move16" => Move(0x5400),
        "move32" => Move(0x6400),
        "move8bm" => Move(0xa400),
        "move8wm" => Move(0xb400),
        "move16bm" => Move(0xc400),
        "move16wm" => Move(0xd400),
        "move32bm" => Move(0xe400),
        "move32wm" => Move(0xf400),
        "move16c" | "mov16c" => Count(0x04c0),
        "move16cbm" | "mov16cbm" => Count(0x0ac0),
        "move16cwm" | "mov16cwm" => Count(0x0cc0),
        _ => return None,
    })
}

pub(super) fn block(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    form: Block,
    parts: &[&[Token]],
    req: &InsnRequest<'_>,
) -> Option<Vec<Variant>> {
    use encode::{ABS, CONTROL, IND, MEM_ALT, PCREL, POST};
    let move16 = matches!(form, Block::Move(0x5400));
    let (opcode, ext, src, dst, allowed) = match (form, parts) {
        (Block::Clear(size), [dst]) => {
            let (_, ea) = address(cx, cpu, size, dst, MEM_ALT)?;
            return Some(words(0x0e00 | size.bits() << 6, 0x081e, ea));
        }
        (Block::Move(ext), [src, dst]) => (0x0ec0, ext, src, dst, MEM_ALT),
        (Block::Count(opcode), [count, src, dst]) => {
            let n = vector_reg(cx, count)?;
            let ext = (n & 7) << 13 | (n >> 3) << 11 | 0x0400;
            (opcode, ext, src, dst, CONTROL & !PCREL)
        }
        _ => return None,
    };
    let src = unbanked(cx, src)?;
    let dst = unbanked(cx, dst)?;
    let (from, to) = (encode::class(&src), encode::class(&dst));
    if from & (allowed | PCREL) == 0 || to & allowed == 0 {
        return None;
    }
    // Preserve the original 68040 MOVE16 where its addressing modes suffice.
    if move16
        && matches!(
            (from, to),
            (POST, POST) | (IND | POST, ABS) | (ABS, IND | POST)
        )
    {
        use super::super::generic;
        return generic::assemble(cx, cpu, "move16", generic::forms("move16")?, req);
    }
    let ctx = EaCtx {
        cpu,
        size: Sz::L,
        float: None,
    };
    let source = Part::low(encode::ea(cx, &src, ctx)?);
    two_addresses(opcode, ext, source, encode::ea(cx, &dst, ctx)?)
}

fn two_addresses(
    opcode: u16,
    ext: u16,
    source: Part,
    dest: Vec<encode::Alt>,
) -> Option<Vec<Variant>> {
    // The destination mode belongs in the low six bits of word two.
    // Only PC-relative addresses relax, so the writable EA has one form.
    let [field] = dest.as_slice() else {
        return None;
    };
    let second = Part::fixed((ext | field.field).to_be_bytes().to_vec());
    Some(build(
        opcode,
        vec![
            second,
            source,
            Part {
                alts: dest,
                place: Place::None,
            },
        ],
    ))
}
