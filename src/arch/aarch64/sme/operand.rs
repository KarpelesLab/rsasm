//! Operands shared by streaming SVE and matrix instructions.
//! Keep the register bank and element type until the encoding is selected.
//! In particular, predicates and counters share the same registers, but
//! their names are not interchangeable on every instruction.

use super::{AsmCtx, Cursor, Punct, Token};
use crate::arch::aarch64::{reg, table};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Bank {
    P,
    Pn,
    X,
    W,
    Sp,
    Z,
    Horizontal,
    Vertical,
    Za,
    Tile,
    Zt,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    B,
    H,
    S,
    D,
    Q,
    Bare,
}

impl Size {
    pub(super) fn code(self) -> Option<u32> {
        (self != Size::Bare).then_some(self as u32)
    }

    pub(super) fn predicate(self) -> Option<u32> {
        self.code().filter(|&n| n < 4)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Reg(pub Bank, pub u32, pub Size);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Op {
    Reg(Reg),
    Pred(Reg, bool), // true for zeroing, false for merging
    Indexed {
        base: u32,
        index: u32,
        shift: u32,
    },
    List {
        first: Reg,
        len: u32,
        stride: u32,
    },
    Lane(Reg, u32),
    Slice {
        reg: Reg,
        w: u32,
        offset: u32,
        width: u32,
        vg: u32,
    },
    TableVector(u32),
    IndexedPair(Reg, u32),
    Address {
        base: u32,
        offset: i64,
        bare: bool,
    },
    Vl(u32),
    Shift(u32),
}

pub(super) fn word<'a>(cx: &'a AsmCtx<'_>, t: &Token) -> Option<&'a str> {
    Some(cx.name(t.ident()?))
}

pub(super) fn number(text: &str, limit: u32) -> Option<u32> {
    if text.is_empty()
        || text.len() > 2
        || (text.len() == 2 && text.starts_with('0'))
        || !text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok().filter(|&n| n < limit)
}

pub(super) fn named(text: &str) -> Option<Reg> {
    use Bank::*;
    use Size::*;
    let (name, size) = match text.split_once('.') {
        None => (text, Bare),
        Some((base, suffix)) => (
            base,
            match suffix {
                "b" => B,
                "h" => H,
                "s" => S,
                "d" => D,
                "q" => Q,
                _ => return None,
            },
        ),
    };
    let (bank, index) = if let Some(num) = name.strip_prefix("pn") {
        (Pn, number(num, 16)?)
    } else if let Some(num) = name.strip_prefix('p') {
        (P, number(num, 16)?)
    } else if name == "za" {
        (Za, 0)
    } else if let Some(num) = name.strip_prefix("za") {
        let size = size.code()?;
        let (bank, num) = if let Some(n) = num.strip_suffix('h') {
            (Horizontal, n)
        } else if let Some(n) = num.strip_suffix('v') {
            (Vertical, n)
        } else {
            (Tile, num)
        };
        (bank, number(num, 1 << size)?)
    } else if name == "zt0" && size == Bare {
        (Zt, 0)
    } else if let Some(num) = name.strip_prefix('z') {
        (Z, number(num, 32)?)
    } else {
        let r = reg::lookup(name)?;
        if size != Bare || !r.is_gpr() {
            return None;
        }
        let bank = match (r.class, r.sp) {
            (reg::RegClass::X, true) => Sp,
            (reg::RegClass::X, false) => X,
            (reg::RegClass::W, false) => W,
            _ => return None,
        };
        (bank, u32::from(r.num))
    };
    Some(Reg(bank, index, size))
}

pub(super) fn register(cx: &AsmCtx<'_>, t: &[Token]) -> Option<Reg> {
    let [t] = t else { return None };
    named(&cx.arm_register(t.ident()?))
}

fn bracketed(t: &[Token]) -> Option<&[Token]> {
    let [l, body @ .., r] = t else { return None };
    (l.is_punct(Punct::LBracket) && r.is_punct(Punct::RBracket)).then_some(body)
}

fn offset(cx: &mut AsmCtx<'_>, t: &[Token]) -> Option<u32> {
    table::constant(cx, t, "a non-negative index")?
        .try_into()
        .ok()
}

/// A list may wrap at the end of a register bank. A range is always
/// consecutive. Explicit register lists can describe a constant stride.
fn list(cx: &AsmCtx<'_>, t: &[Token]) -> Option<Op> {
    let [open, first, body @ .., close] = t else {
        return None;
    };
    if !open.is_punct(Punct::LBrace) || !close.is_punct(Punct::RBrace) {
        return None;
    }
    let first = register(cx, std::slice::from_ref(first))?;
    let Reg(bank, n, elem) = first;
    let modulus = match bank {
        Bank::P => 16,
        Bank::Z => 32,
        _ => return None,
    };
    let distance = |tok: &Token| {
        let Reg(b, i, e) = register(cx, std::slice::from_ref(tok))?;
        (b == bank && elem == e).then_some((i + modulus - n) % modulus)
    };
    let (len, stride) = if let [dash, last] = body
        && dash.is_punct(Punct::Minus)
    {
        (distance(last)? + 1, 1)
    } else {
        if body.len() > 6 || body.len() % 2 != 0 {
            return None;
        }
        let stride = if let Some(next) = body.get(1) {
            distance(next)?
        } else {
            1
        };
        for (i, pair) in body.as_chunks::<2>().0.iter().enumerate() {
            if !pair[0].is_punct(Punct::Comma) || distance(&pair[1])? != (i as u32 + 1) * stride {
                return None;
            }
        }
        (body.len() as u32 / 2 + 1, stride)
    };
    Some(Op::List { first, len, stride })
}

fn address(cx: &mut AsmCtx<'_>, t: &[Token]) -> Option<Op> {
    let parts = Cursor::new(t).split_commas();
    let Reg(bank @ (Bank::Sp | Bank::X), base, _) = register(cx, parts.first()?)? else {
        return None;
    };
    if bank == Bank::X && base == 31 {
        return None;
    }
    if let [_, index, more @ ..] = parts.as_slice()
        && let Some(Reg(Bank::X, index, _)) = register(cx, index)
    {
        let shift = match more {
            [] => 0,
            [[lsl, imm @ ..]] if word(cx, lsl)?.eq_ignore_ascii_case("lsl") => offset(cx, imm)?,
            _ => return None,
        };
        return Some(Op::Indexed { base, index, shift });
    }
    let offset = match parts.as_slice() {
        [_] => 0,
        [_, off, [mul, vl]]
            if word(cx, mul)?.eq_ignore_ascii_case("mul")
                && word(cx, vl)?.eq_ignore_ascii_case("vl") =>
        {
            table::constant(cx, off, "a vector-length offset")?
        }
        [_, off] if table::constant(cx, off, "a vector-length offset")? == 0 => 0,
        _ => return None,
    };
    Some(Op::Address {
        base,
        offset,
        bare: parts.len() == 1,
    })
}

pub(super) fn parse(cx: &mut AsmCtx<'_>, t: &[Token]) -> Option<Op> {
    use Bank::*;
    let first = t.first()?;
    if first.is_punct(Punct::LBrace) {
        let close = t.iter().position(|tok| tok.is_punct(Punct::RBrace))?;
        let group = list(cx, &t[..=close])?;
        return match (&t[close + 1..], group) {
            ([], op) => Some(op),
            (
                index,
                Op::List {
                    first,
                    len: 2,
                    stride: 1,
                },
            ) => Some(Op::IndexedPair(first, offset(cx, bracketed(index)?)?)),
            _ => None,
        };
    }
    if let Some(body) = bracketed(t) {
        return address(cx, body);
    }
    let s = cx.arm_register(first.ident()?);
    if t.len() == 1 {
        return match s.as_ref() {
            "vlx2" => Some(Op::Vl(2)),
            "vlx4" => Some(Op::Vl(4)),
            _ => named(&s).map(Op::Reg),
        };
    }
    let reg = named(&s)?;
    if let [_, slash, mode] = t
        && slash.is_punct(Punct::Slash)
    {
        let mode = word(cx, mode)?;
        return if mode.eq_ignore_ascii_case("z") {
            Some(Op::Pred(reg, true))
        } else if mode.eq_ignore_ascii_case("m") {
            Some(Op::Pred(reg, false))
        } else {
            None
        };
    }
    let body = bracketed(&t[1..])?;
    let parts = Cursor::new(body).split_commas();
    match parts.as_slice() {
        [i] if reg.0 == Zt && i.first()?.is_punct(Punct::Hash) => None,
        [i] => Some(Op::Lane(reg, offset(cx, i)?)),
        [i, [mul, vl]]
            if reg.0 == Zt
                && word(cx, mul)?.eq_ignore_ascii_case("mul")
                && word(cx, vl)?.eq_ignore_ascii_case("vl") =>
        {
            Some(Op::TableVector(offset(cx, i)?))
        }
        [sel, i, group @ ..] => {
            let Reg(W, w, _) = register(cx, sel)? else {
                return None;
            };
            let vg = match group {
                [] => 0,
                [[vg]] if word(cx, vg)?.eq_ignore_ascii_case("vgx2") => 2,
                [[vg]] if word(cx, vg)?.eq_ignore_ascii_case("vgx4") => 4,
                _ => return None,
            };
            let (offset, width) =
                if let Some(colon) = i.iter().position(|t| t.is_punct(Punct::Colon)) {
                    let low = offset(cx, &i[..colon])?;
                    let high = offset(cx, &i[colon + 1..])?;
                    let width = match high.checked_sub(low)? {
                        1 => 2,
                        3 => 4,
                        _ => return None,
                    };
                    if !low.is_multiple_of(width) {
                        return None;
                    }
                    (low, width)
                } else {
                    (offset(cx, i)?, 1)
                };
            Some(Op::Slice {
                reg,
                w,
                offset,
                width,
                vg,
            })
        }
        _ => None,
    }
}
