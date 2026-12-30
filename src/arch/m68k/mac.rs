//! ColdFire MAC and EMAC (ColdFire Family Programmer's Reference Manual).
//! A parallel load moves the multipliers to the extension word and inverts
//! the low accumulator-select bit. The addressing modes are the same ones
//! the ordinary effective-address encoder uses, restricted to (An), (An)+,
//! -(An) and (d16,An).

use super::encode::{self, EaCtx, Part, Sz};
use super::operand::{self, Base, Mode, register_text};
use super::{Cpu, EMAC_B, f, reg};
use crate::arch::{AsmCtx, InsnRequest};
use crate::lexer::{Punct, Token};
use crate::section::Variant;

fn special(cx: &AsmCtx<'_>, piece: &[Token]) -> Option<u16> {
    Some(match register_text(cx, piece)?.as_ref() {
        "acc" | "acc0" => 0,
        "acc1" => 1,
        "acc2" => 2,
        "acc3" => 3,
        "macsr" => 4,
        "accext01" => 5,
        "mask" => 6,
        "accext23" => 7,
        _ => return None,
    })
}

struct Multiply {
    long: bool,
    subtract: bool,
    second_subtract: Option<bool>,
}

fn operation(name: &str) -> Option<Multiply> {
    let stem = name
        .strip_suffix(['w', 'l'])
        .map_or(name, |s| s.strip_suffix('.').unwrap_or(s));
    let (subtract, second_subtract) = match stem {
        "mac" => (false, None),
        "msac" => (true, None),
        "maaac" => (false, Some(false)),
        "masac" => (false, Some(true)),
        "msaac" => (true, Some(false)),
        "mssac" => (true, Some(true)),
        _ => return None,
    };
    Some(Multiply {
        long: name.ends_with('l'),
        subtract,
        second_subtract,
    })
}

pub(super) fn handles(cx: &AsmCtx<'_>, cpu: Cpu, name: &str, req: &InsnRequest<'_>) -> bool {
    match name {
        "movclr" | "movclr.l" | "movclrl" => true,
        "move" | "move.l" | "movel" if cpu.coldfire() => req
            .cursor()
            .split_commas()
            .iter()
            .any(|p| special(cx, p).is_some()),
        _ => operation(name).is_some(),
    }
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    name: &str,
    req: &InsnRequest<'_>,
) -> Option<Vec<Variant>> {
    if !cpu.coldfire() || !cpu.has(f::MCFMAC | f::MCFEMAC) {
        cx.error(
            req.mnemonic_span,
            format!("`{name}` needs a ColdFire MAC or EMAC"),
        );
        return None;
    }
    let parts = req.cursor().split_commas();
    let before = cx.diags.error_count();
    let out = if let Some(op) = operation(name) {
        if op.second_subtract.is_some() && !cpu.has(EMAC_B) {
            cx.error(
                req.mnemonic_span,
                format!("`{name}` needs ColdFire EMAC revision B"),
            );
            return None;
        }
        multiply(cx, cpu, &parts, op)
    } else {
        transfer(cx, cpu, &parts, name.starts_with("movclr"))
    };
    if out.is_none() && cx.diags.error_count() == before {
        cx.error(
            req.span,
            format!("invalid operands for `{name}` on a {}", cpu.describe()),
        );
    }
    out
}

fn gpr(cx: &AsmCtx<'_>, part: &[Token], word: bool) -> Option<(u16, u16)> {
    let text = register_text(cx, part)?;
    let (reg, upper) = if !word {
        (text.as_ref(), 0)
    } else if let Some(reg) = text.strip_suffix('u') {
        (reg, 1)
    } else {
        (text.strip_suffix('l')?, 0)
    };
    let n = reg::lookup(reg.strip_suffix('.').unwrap_or(reg), true)?.index_bits()?;
    Some((u16::from(n), upper))
}

fn transfer(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    parts: &[&[Token]],
    clear: bool,
) -> Option<Vec<Variant>> {
    let [src, dst] = parts else {
        return None;
    };
    let from = special(cx, src);
    let to = special(cx, dst);
    let emac = cpu.has(f::MCFEMAC);
    if !emac && (clear || from.into_iter().chain(to).any(|n| !matches!(n, 0 | 4 | 6))) {
        return None;
    }
    let word = match (from, to) {
        (Some(0..=3), None) if clear => 0xa1c0 | (from? << 9) | gpr(cx, dst, false)?.0,
        _ if clear => return None,
        (Some(4), None) if register_text(cx, dst).as_deref() == Some("ccr") => 0xa9c0,
        (Some(x), Some(y)) if emac && x < 4 && y < 4 => 0xa110 | (y << 9) | x,
        (Some(x), None) => 0xa180 | (x << 9) | gpr(cx, dst, false)?.0,
        (None, Some(x)) => {
            let base = 0xa100 | (x << 9);
            if let Some((reg, _)) = gpr(cx, src, false) {
                base | reg
            } else {
                let op = operand::single(cx, src)?;
                let Mode::Imm(e, span) = op.mode else {
                    return None;
                };
                let (bytes, fixups) = encode::immediate(cx, e, Sz::L, span)?;
                return Some(encode::build(base | 0x3c, vec![Part::words(bytes, fixups)]));
            }
        }
        _ => return None,
    };
    Some(encode::build(word, vec![]))
}

fn multiply(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    parts: &[&[Token]],
    op: Multiply,
) -> Option<Vec<Variant>> {
    let [left, right, tail @ ..] = parts else {
        return None;
    };
    let Multiply {
        long,
        subtract,
        second_subtract,
    } = op;
    let mut tail = tail;
    let (ry, uy) = gpr(cx, left, !long)?;
    let (rx, ux) = gpr(cx, right, !long)?;
    let mut ext = (u16::from(long) << 11) | (u16::from(subtract) << 8) | (ux << 7) | (uy << 6);
    let acc = if let Some(sub) = second_subtract {
        // CFPRM ch. 6. The secondary accumulator and its sign occupy
        // extension bits 3..1. Bit 0 selects dual accumulation. Only
        // the optional scale may precede the accumulator pair.
        let [scale @ .., primary, secondary] = tail else {
            return None;
        };
        let x = special(cx, primary)?;
        let w = special(cx, secondary)?;
        if scale.len() > 1 || x > 3 || w > 3 {
            return None;
        }
        tail = scale;
        ext |= (w << 2) | (u16::from(sub) << 1) | 1;
        x
    } else if let Some((last, rest)) = tail.split_last()
        && let Some(n) = special(cx, last)
    {
        if !cpu.has(f::MCFEMAC) || n > 3 {
            return None;
        }
        tail = rest;
        n
    } else {
        0
    };
    ext |= (acc & 2) << 3;
    if tail.len() % 2 == 1 {
        let (scale, rest) = tail.split_first()?;
        ext |= match *scale {
            [t] if t.is_punct(Punct::Shl) => 0x200,
            [t] if t.is_punct(Punct::Shr) => 0x600,
            _ => {
                let Mode::Imm(e, _) = operand::single(cx, scale)?.mode else {
                    return None;
                };
                match cx.constant(e)? {
                    1 => 0x200,
                    -1 => 0x600,
                    _ => return None,
                }
            }
        };
        tail = rest;
    }
    let reg_field = |n: u16| ((n & 7) << 9) | ((n & 8) << 3);
    let mut opcode = 0xa000 | ((acc & 1) << 7);
    let mut pieces = vec![];
    match tail {
        [] => opcode |= reg_field(rx) | ry,
        [ea, dst] => {
            opcode ^= 0x80;
            opcode |= reg_field(gpr(cx, dst, false)?.0);
            ext |= (rx << 12) | ry;
            let ea = if ea.last().is_some_and(|t| t.is_punct(Punct::Amp)) {
                ext |= 0x20;
                &ea[..ea.len() - 1]
            } else {
                ea
            };
            let op = operand::single(cx, ea)?;
            if !matches!(
                op.mode,
                Mode::Ind(_)
                    | Mode::PostInc(_)
                    | Mode::PreDec(_)
                    | Mode::Indexed {
                        base: Base::A(_),
                        index: None,
                        ..
                    }
            ) || !op.brace.is_empty()
            {
                return None;
            }
            pieces.push(Part::low(encode::ea(
                cx,
                &op,
                EaCtx {
                    cpu,
                    size: Sz::L,
                    float: None,
                },
            )?));
        }
        _ => return None,
    }
    pieces.insert(0, Part::fixed(ext.to_be_bytes().to_vec()));
    Some(encode::build(opcode, pieces))
}
