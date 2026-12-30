//! Apollo multimedia extension, AC68080 PRM pp. 50–86. The low four
//! bits of each vector register are in the address or extension word.
//! The opcode carries the high bits in positions 8, 7 and 6.
use super::super::float::Float;
use super::{
    AsmCtx, Cpu, EaCtx, Part, Sz, Token, Variant, build, encode, immediate, number, operand,
    register_text, vector_reg,
};
use crate::lexer::Punct;

pub(super) enum Form {
    Read(u16),
    Write(u16),
    Binary(u16),
    Pack(u16),
    Butterfly(u16),
    Unpack,
    Transpose(u16),
    Minterm,
    StoreM3,
    Not,
    Vperm,
}

pub(super) fn lookup(op: &str) -> Option<Form> {
    use Form::*;
    Some(match op {
        "transhi" => Transpose(0x02),
        "translo" => Transpose(0x03),
        "load" => Read(0x01),
        "loadi" => Read(0x1001),
        "store" => Write(0x04),
        "storei" => Write(0x0104),
        "storem" => Pack(0x05),
        "packuswb" => Pack(0x06),
        "pack3216" => Pack(0x07),
        "pand" => Binary(0x08),
        "por" => Binary(0x09),
        "pnot" => Not,
        "peor" => Binary(0x0a),
        "pandn" => Binary(0x0b),
        "pavgb" => Binary(0x0c),
        "paddb" => Binary(0x10),
        "paddw" => Binary(0x11),
        "psubb" => Binary(0x12),
        "psubw" => Binary(0x13),
        "paddusb" => Binary(0x14),
        "paddusw" => Binary(0x15),
        "psubusb" => Binary(0x16),
        "psubusw" => Binary(0x17),
        "pmul88" => Binary(0x18),
        "pmula" => Binary(0x19),
        "pmulh" => Binary(0x1a),
        "pmull" => Binary(0x1b),
        "bflyb" => Butterfly(0x1c),
        "bflyw" => Butterfly(0x1d),
        "unpack1632" => Unpack,
        "pcmpeqb" => Binary(0x20),
        "pcmpeqw" => Binary(0x21),
        "pcmphib" => Binary(0x22),
        "pcmphiw" => Binary(0x23),
        "storec" => Pack(0x24),
        "storeilm" => Pack(0x25),
        "storem3" => StoreM3,
        "c2p" => Read(0x28),
        "bsel" => Binary(0x29),
        "minterm" => Minterm,
        "pcmpgeb" => Binary(0x2c),
        "pcmpgew" => Binary(0x2d),
        "pcmpgtb" => Binary(0x2e),
        "pcmpgtw" => Binary(0x2f),
        "pminsb" => Binary(0x30),
        "pminsw" => Binary(0x31),
        "pminub" => Binary(0x32),
        "pminuw" => Binary(0x33),
        "pmaxsb" => Binary(0x34),
        "pmaxsw" => Binary(0x35),
        "pmaxub" => Binary(0x36),
        "pmaxuw" => Binary(0x37),
        "lslq" => Binary(0x38),
        "lsrq" => Binary(0x39),
        "vperm" => Vperm,
        _ => return None,
    })
}

fn words(x: u16, y: u16, code: u16) -> (u16, u16) {
    (
        0xfe00 | ((x >> 4) << 7) | ((y >> 4) << 6),
        ((x & 15) << 12) | ((y & 15) << 8) | code,
    )
}

fn regs(a: u16, b: u16, d: u16, code: u16) -> Vec<Variant> {
    let (base, ext) = words(b, d, code);
    let first = base | ((a >> 4) << 8) | (a & 15);
    build(first, vec![Part::fixed(ext.to_be_bytes().to_vec())])
}

/// The sole field holds a base register. The remaining registers are
/// implicit. A pair uses D0:D1 and a group of four uses E0-E3.
fn group(cx: &AsmCtx<'_>, t: &[Token], count: u16) -> Option<u16> {
    let sep = if count == 2 {
        Punct::Colon
    } else {
        Punct::Minus
    };
    let mut parts = t.split(|tok| tok.is_punct(sep));
    let start = vector_reg(cx, parts.next()?)?;
    if !start.is_multiple_of(count) {
        return None;
    }
    match parts.next() {
        Some(last) if vector_reg(cx, last)? == start + count - 1 && parts.next().is_none() => {
            Some(start)
        }
        None if count == 4 => Some(start),
        _ => None,
    }
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    form: Form,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let r = |p| vector_reg(cx, p);
    let (ea, x, y, code, store) = match (form, parts) {
        (Form::Read(code), [src, dst]) => (src, 0, r(dst)?, code, false),
        (Form::Write(code), [src, dst]) => (dst, r(src)?, 0, code, true),
        (Form::Binary(code), [src, a, b]) => (src, r(a)?, r(b)?, code, false),
        (Form::Pack(code), [a, b, dst]) => (dst, r(a)?, r(b)?, code, true),
        (Form::Butterfly(code), [src, b, dst]) => (src, r(b)?, group(cx, dst, 2)?, code, false),
        (Form::Unpack, [src, dst]) => (src, 0, group(cx, dst, 2)?, 0x1e, false),
        (Form::Transpose(code), [src, dst]) if matches!(size, "" | "q") => {
            let a = group(cx, src, 4)?;
            let d = group(cx, dst, 2)?;
            return Some(regs(a, 0, d, code));
        }
        (Form::Minterm, [src, dst]) if matches!(size, "" | "q") => {
            // Keep the existing single-register spelling for raw operands.
            // For the PRM's four-register range check both endpoints.
            let a = r(src).or_else(|| group(cx, src, 4))?;
            return Some(regs(a, 0, r(dst)?, 0x2a));
        }
        (Form::Not, [src, dst]) if matches!(size, "" | "q") => {
            // PRM p. 66: PEOR.W #-1,src,dst repeats $FFFF four times.
            let (first, second) = words(r(src)?, r(dst)?, 0x0a);
            let mut v = Variant::new((first | 0x013c).to_be_bytes().to_vec());
            v.bytes.extend(second.to_be_bytes());
            v.bytes.extend([0xff, 0xff]);
            return Some(vec![v]);
        }
        (Form::StoreM3, [src, mask, dst]) => {
            let src = r(src)?;
            let m = if let Some(m) = r(mask) {
                m
            } else {
                let op = operand::single(cx, mask)?;
                let Some(m @ 0..=3) = cx.constant(immediate(&op)?) else {
                    cx.error(op.span, "STOREM3 mask mode must be 0 through 3");
                    return None;
                };
                m as u16
            };
            (dst, src, m, 0x26, true)
        }
        (Form::Vperm, [imm, a, b, c]) if matches!(size, "" | "l") => {
            let (a, b, c) = (r(a)?, r(b)?, r(c)?);
            let op = operand::single(cx, imm)?;
            let (bytes, fixups) = encode::immediate(cx, immediate(&op)?, Sz::L, op.span)?;
            let (base, second) = words(b, c, a & 15);
            let first = base | 0x3f | ((a >> 4) << 8);
            return Some(build(
                first,
                vec![
                    Part::fixed(second.to_be_bytes().to_vec()),
                    Part::words(bytes, fixups),
                ],
            ));
        }
        _ => return None,
    };
    let (mut first, second) = words(x, y, code);
    let mut words = vec![Part::fixed(second.to_be_bytes().to_vec())];
    if let Some(n) = vector_reg(cx, ea) {
        if !matches!(size, "" | "q") {
            return None;
        }
        first |= ((n >> 4) << 8) | (n & 15);
    } else {
        if register_text(cx, ea)
            .is_some_and(|s| number(&s, 'e').is_some() || number(&s, 'd').is_some())
        {
            return None;
        }
        let (op, b_base) = operand::apollo(cx, ea)?;
        if b_base {
            first |= 0x100;
        }
        let modes = if store { encode::MEM_ALT } else { encode::DATA };
        if encode::class(&op) & modes == 0 || !op.brace.is_empty() {
            return None;
        }
        let float = match size {
            "" | "q" => Some(Float::Double),
            "w" if immediate(&op).is_some() => {
                first |= 0x100;
                None
            }
            _ => return None,
        };
        words.push(Part::low(encode::ea(
            cx,
            &op,
            EaCtx {
                cpu,
                size: Sz::W,
                float,
            },
        )?));
    }
    Some(build(first, words))
}
