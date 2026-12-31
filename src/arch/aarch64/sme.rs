//! SME and SVE instructions with predicate counters, indexed predicates
//! and matrix operands. Arm DDI 0602 defines the per-form feature gates.

mod arithmetic;
mod forms;
mod group;
mod lookup;
mod operand;
mod tile;

use super::{cpu, cpu_data, encode};
use crate::arch::{AsmCtx, InsnRequest};
use crate::cursor::Cursor;
use crate::lexer::{Punct, Token};
use crate::section::Variant;
use operand::{Bank::*, Op, Reg, Size};

fn is_matrix(cx: &AsmCtx<'_>, tok: &Token) -> bool {
    tok.ident().is_some_and(|n| {
        let matrix = |s: &str| matches!(s.as_bytes(), [b'z' | b'Z', b'a' | b'A' | b't' | b'T', ..]);
        if cx.arm_aliases.is_none() {
            matrix(cx.name(n))
        } else {
            matrix(&cx.arm_register(n))
        }
    })
}

/// Only intercept overloaded mnemonics when the operands select a matrix,
/// a counter or a pair. Other SVE and integer forms keep their own parser.
pub(super) fn owns(cx: &AsmCtx<'_>, name: &str, toks: &[Token]) -> bool {
    let list = toks.first().is_some_and(|t| t.is_punct(Punct::LBrace));
    let token = match name {
        "aesdimc" | "aesemc" => return true,
        "luti2" | "luti4" | "luti6" => {
            return list || toks.get(2).is_some_and(|t| is_matrix(cx, t));
        }
        "sel" | "aese" | "aesd" | "pmull" | "pmlal" => return list,
        "ldnt1b" | "ldnt1h" | "ldnt1w" | "ldnt1d" | "stnt1b" | "stnt1h" | "stnt1w" | "stnt1d"
        | "ld1b" | "ld1h" | "ld1w" | "ld1d" | "ld1q" | "st1b" | "st1h" | "st1w" | "st1d"
        | "st1q" => {
            if toks.iter().take(2).any(|t| is_matrix(cx, t)) {
                return true;
            }
            if !list {
                return false;
            }
            Cursor::new(toks)
                .comma_slices()
                .nth(1)
                .and_then(|s| s.first())
        }
        "zero" | "psel" | "pext" | "mova" | "movaz" | "movt" | "addha" | "addva" | "smopa"
        | "smops" | "sumopa" | "sumops" | "umopa" | "umops" | "usmopa" | "usmops" | "bmopa"
        | "bmops" | "bfmopa" | "bfmops" | "fmopa" | "fmops" => return true,
        "mov" if toks.iter().any(|t| is_matrix(cx, t)) => return true,
        "ldr" | "str" if toks.first().is_some_and(|t| is_matrix(cx, t)) => return true,
        "whilege" | "whilegt" | "whilehi" | "whilehs" | "whilele" | "whilelo" | "whilels"
        | "whilelt" => {
            if list {
                return true;
            }
            toks.first()
        }
        "cntp" => toks.get(2),
        _ if (list
            || toks.get(2).is_some_and(|t| t.is_punct(Punct::LBrace))
            || toks.first().is_some_and(|t| is_matrix(cx, t)))
            && arithmetic::forms(name).is_some() =>
        {
            return true;
        }
        "mov" | "ldr" | "str" | "ptrue" | "pfalse" => toks.first(),
        _ => return false,
    };
    token.and_then(Token::ident).is_some_and(|n| {
        matches!(
            cx.arm_register(n).as_bytes(),
            [b'p' | b'P', b'n' | b'N', b'0'..=b'9', ..]
        )
    })
}

fn extension(key: &str) -> cpu::Set {
    cpu_data::EXTENSIONS
        .iter()
        .find(|e| e.key == key)
        .expect("AArch64 extension")
        .value
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    name: &str,
) -> Option<Vec<Variant>> {
    let result = if name == "zero"
        && req
            .operands
            .first()
            .is_some_and(|t| t.is_punct(Punct::LBrace))
    {
        zero(cx, req.operands)
    } else {
        let mut ops = Vec::with_capacity(5);
        for mut part in req.cursor().comma_slices() {
            if ops.is_empty()
                && (name.starts_with("ld1") || name.starts_with("st1"))
                && part.first().is_some_and(|t| is_matrix(cx, t))
            {
                cx.error(
                    req.span,
                    "invalid tile transfer, expected a slice in braces",
                );
                return None;
            }
            if ops.is_empty()
                && (name.starts_with("ld1") || name.starts_with("st1"))
                && let [open, inner @ .., close] = part
                && open.is_punct(Punct::LBrace)
                && close.is_punct(Punct::RBrace)
                && inner.first().is_some_and(|t| is_matrix(cx, t))
            {
                part = inner;
            }
            if ops.len() == 2
                && matches!(
                    name,
                    "sqrshr"
                        | "sqrshrn"
                        | "sqrshru"
                        | "sqrshrun"
                        | "sqshrn"
                        | "sqshrun"
                        | "uqrshr"
                        | "uqrshrn"
                        | "uqshrn"
                )
            {
                let value = super::table::constant(cx, part, "a shift amount")?;
                ops.push(Op::Shift(u32::try_from(value).unwrap_or(u32::MAX)));
                continue;
            }
            let Some(op) = operand::parse(cx, part) else {
                cx.error(
                    part.first().map_or(req.span, |t| t.span),
                    format!("invalid operand for `{name}`"),
                );
                return None;
            };
            ops.push(op);
        }
        predicate(name, &ops)
            .or_else(|| tile::encode(name, &ops))
            .or_else(|| group::encode(name, &ops))
            .or_else(|| lookup::encode(name, &ops))
            .or_else(|| arithmetic::encode(name, &ops))
    };
    let Some((word, need, feature)) = result else {
        cx.error(
            req.span,
            format!("invalid register, list or index for `{name}`"),
        );
        return None;
    };
    if !cpu::supports(cx.state, need) {
        let message = if feature.is_empty() {
            cpu::unsupported(cx.state, name, need)
        } else {
            format!("`{name}` with these operands needs {feature}")
        };
        cx.error(req.mnemonic_span, message);
        return None;
    }
    Some(vec![encode::word(word)])
}

type Encoding = (u32, cpu::Set, &'static str);

/// ZERO uses one bit per 64-bit tile. A smaller element size selects all
/// the interleaved D tiles representing that tile, e.g. ZA1.H = 0xaa.
fn zero(cx: &AsmCtx<'_>, tokens: &[Token]) -> Option<Encoding> {
    let [open, body @ .., close] = tokens else {
        return None;
    };
    if !open.is_punct(Punct::LBrace) || !close.is_punct(Punct::RBrace) {
        return None;
    }
    let mask = match operand::register(cx, body) {
        Some(Reg(Za, _, Size::Bare)) => 0xff,
        Some(Reg(Zt, _, Size::Bare)) => return Some((0xc048_0001, extension("sme2"), "+sme2")),
        _ => {
            let mut mask = 0;
            for part in Cursor::new(body).comma_slices() {
                let Reg(Tile, n, e) = operand::register(cx, part)? else {
                    return None;
                };
                let bits = e.predicate()?;
                mask |= [0xff, 0x55, 0x11, 1][bits as usize] << n;
            }
            mask
        }
    };
    Some((0xc008_0000 | mask, cpu_data::SME, "+sme"))
}

fn predicate(name: &str, ops: &[Op]) -> Option<Encoding> {
    use Op::{Address, Lane, List, Reg as R, Slice, Vl};
    use Size::{B, Bare};
    let word = match (name, ops) {
        // imm5 is a one-hot element size below the lane number, divided
        // between bits 23:22 and 20:18 around a fixed bit at 21.
        (
            "psel",
            [
                R(Reg(P | Pn, d, Bare)),
                R(Reg(P | Pn, n, Bare)),
                Slice {
                    reg: Reg(P, m, e),
                    width: 1,
                    vg: 0,
                    w,
                    offset,
                },
            ],
        ) if (12..=15).contains(w) => {
            let size = e.predicate()?;
            if *offset >= 16 >> size {
                return None;
            }
            let imm = (offset * 2 + 1) << size;
            let word = 0x2520_4000
                | (imm & 24) << 19
                | (imm & 7) << 18
                | (w - 12) << 16
                | n << 10
                | m << 5
                | d;
            return Some((word, cpu::mnemonic_feats("psel"), "+sme or +sve2p1"));
        }
        ("pext", [dst, Lane(Reg(Pn, n, Bare), index)]) if *n >= 8 => {
            let (base, d, e) = match dst {
                R(Reg(P, d, e)) if *index < 4 => (0x2520_7010, d, e),
                List {
                    first: Reg(P, d, e),
                    len: 2,
                    stride: 1,
                } if *index < 2 => (0x2520_7410, d, e),
                _ => return None,
            };
            base | e.predicate()? << 22 | index << 8 | (n - 8) << 5 | d
        }
        ("cntp", [R(Reg(X, d, Bare)), R(Reg(Pn, n, e)), Vl(v)]) => {
            0x2520_8200 | e.predicate()? << 22 | (v >> 2) << 10 | n << 5 | d
        }
        ("ptrue", [R(Reg(Pn, d, e))]) if *d >= 8 => 0x2520_7810 | e.predicate()? << 22 | (d - 8),
        ("pfalse", [R(Reg(Pn, d, B))]) => {
            return Some((
                0x2518_e400 | d,
                cpu::mnemonic_feats("pfalse"),
                "+sve or +sme",
            ));
        }
        ("mov", [R(Reg(Pn, d, B)), R(Reg(Pn, n, B))]) => {
            return Some((
                0x2580_4000 | n << 16 | n << 10 | n << 5 | d,
                cpu::mnemonic_feats("pfalse"),
                "+sve or +sme",
            ));
        }
        ("ldr" | "str", [R(Reg(Pn, n, Bare)), Address { base, offset, .. }])
            if (-256..256).contains(offset) =>
        {
            let imm = *offset as u32 & 0x1ff;
            let op = if name == "ldr" {
                0x8580_0000
            } else {
                0xe580_0000
            };
            return Some((
                op | (imm >> 3) << 16 | (imm & 7) << 10 | base << 5 | n,
                cpu::mnemonic_feats("pfalse"),
                "+sve or +sme",
            ));
        }
        (_, [dst, R(Reg(X, n, Bare)), R(Reg(X, m, Bare)), rest @ ..]) => {
            // The pair encoding puts eq in bit 0. A counter consumes
            // bits 2:0 for PNd and moves eq to bit 3.
            let eq = if rest.is_empty() { 1 } else { 8 };
            let cond = match name {
                "whilege" => 0,
                "whilegt" => eq,
                "whilehi" => 0x800 | eq,
                "whilehs" => 0x800,
                "whilele" => 0x400 | eq,
                "whilelo" => 0xc00,
                "whilels" => 0xc00 | eq,
                "whilelt" => 0x400,
                _ => return None,
            };
            let fields = match (dst, rest) {
                (R(Reg(Pn, d, e)), [Vl(v)]) if *d >= 8 => {
                    e.predicate()? << 22 | (v >> 2) << 13 | (d - 8)
                }
                (
                    List {
                        first: Reg(P, d, e),
                        len: 2,
                        stride: 1,
                    },
                    [],
                ) if d % 2 == 0 => e.predicate()? << 22 | 0x1000 | d,
                _ => return None,
            };
            0x2520_4010 | m << 16 | n << 5 | fields | cond
        }
        _ => return None,
    };
    Some((word, cpu::mnemonic_feats("pext"), "+sme2 or +sve2p1"))
}
