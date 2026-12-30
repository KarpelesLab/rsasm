//! AC68080 PRM pp. 75 and 82–83. Both texture formats start with an
//! indexed EA field. The last word follows a texture-specific format,
//! so a standard 68k index extension would select the wrong coordinates.

use super::super::reg::{self, Reg};
use super::{AsmCtx, Token, Variant, immediate, operand, register_text, vector_reg};
use crate::cursor::Cursor;
use crate::lexer::{Dialect, Punct};

fn address(cx: &AsmCtx<'_>, t: &[Token]) -> Option<u16> {
    let text = register_text(cx, t)?;
    let Reg::A(n) = reg::lookup(&text, cx.dialect == Dialect::Gas)? else {
        return None;
    };
    Some(n.into())
}

fn parenthesized(t: &[Token]) -> Option<Vec<&[Token]>> {
    match t {
        [l, items @ .., r] if l.is_punct(Punct::LParen) && r.is_punct(Punct::RParen) => {
            Some(Cursor::new(items).split_commas())
        }
        _ => None,
    }
}

fn split_width(t: &[Token]) -> Option<(&[Token], &[Token])> {
    let star = t.iter().position(|x| x.is_punct(Punct::Star))?;
    Some((&t[..star], &t[star + 1..]))
}

fn instruction(first: u16, second: u16, third: u16) -> Vec<Variant> {
    let mut bytes = Vec::with_capacity(6);
    for word in [first, second, third] {
        bytes.extend(word.to_be_bytes());
    }
    vec![Variant::new(bytes)]
}

// TEX (An,Ax,Ay*Dm),Dn and REX Dn,(An,Ax,Ay*Dm) use Dm as
// the line width. Ax and Ay supply the integer parts of 16.16 positions.
fn linear(cx: &AsmCtx<'_>, map: &[Token], data: &[Token], write: bool) -> Option<Vec<Variant>> {
    let parts = parenthesized(map)?;
    let [base, x, scaled] = parts.as_slice() else {
        return None;
    };
    let (y, stride) = split_width(scaled)?;
    let stride = vector_reg(cx, stride)?;
    let data = vector_reg(cx, data)?;
    let first = 0xfe30 | ((stride >> 4) << 7) | ((data >> 4) << 6) | address(cx, base)?;
    let second = (stride & 15) << 12 | (data & 15) << 8 | 0x3e | u16::from(write);
    let third = 0x8008 | address(cx, y)? << 12 | address(cx, x)?;
    Some(instruction(first, second, third))
}

fn wrapped(base: u16, v: u16, u: u16, dst: u16, format: u16, width: i64) -> Option<Vec<Variant>> {
    // T selects the square texture size. Bits 10,9,7,1,0 together
    // encode the pixel format. Bit 11 distinguishes this older format.
    let t = match width {
        64 => 0,
        128 => 3,
        256 => 5,
        512 => 6,
        _ => return None,
    };
    if dst >= 8 {
        return None;
    }
    Some(instruction(
        0xfe30 | base,
        u << 12 | dst << 8 | 0x3e,
        0x8800 | v << 12 | format | t << 4,
    ))
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    match (op, size, parts) {
        ("tex", "" | "b", [map, dst]) => linear(cx, map, dst, false),
        ("rex", "" | "b", [src, map]) => linear(cx, map, src, true),
        ("tex", "" | "b" | "w", [base, v, u, imm, dst]) => {
            // Five-operand assembler spelling. vasm 2.0f ignores its
            // immediate. Zero selects the same 64x64 format. For an
            // explicit texture dimension preserve the documented T field.
            let n = operand::single(cx, imm)?;
            let width = cx.constant(immediate(&n)?)?;
            wrapped(
                address(cx, base)?,
                address(cx, v)?,
                address(cx, u)?,
                vector_reg(cx, dst)?,
                if size == "b" { 0 } else { 0x201 },
                if width == 0 { 64 } else { width },
            )
        }
        ("tex8" | "tex16" | "tex24", width, [map, dst]) => {
            let (map, format) = match op {
                "tex8" => (*map, 0),
                "tex16" => (*map, 0x201),
                _ => {
                    let (map, multiplier) = split_width(map)?;
                    if vector_reg(cx, multiplier)? != 0 {
                        return None;
                    }
                    (map, 0x682)
                }
            };
            let outer = parenthesized(map)?;
            let [base, coords] = outer.as_slice() else {
                return None;
            };
            let coords = parenthesized(coords)?;
            let [v, u] = coords.as_slice() else {
                return None;
            };
            wrapped(
                address(cx, base)?,
                address(cx, v)?,
                address(cx, u)?,
                vector_reg(cx, dst)?,
                format,
                width.parse().ok()?,
            )
        }
        _ => None,
    }
}
