//! Compressed register saves, paired moves and table jumps (Zcmp, Zcmt).

use crate::arch::riscv::asm::Asm;
use crate::arch::riscv::encode::Insn;
use crate::arch::riscv::isa;
use crate::arch::riscv::isa_data::Ext;
use crate::arch::riscv::operand::Operands;
use crate::arch::riscv::reg::{self, Reg};
use crate::cursor::Cursor;
use crate::lexer::{Punct, Token};

/// Return the saved-register number for s0 through s11, which occupy
/// two disjoint ranges in the register file.
fn saved(r: Reg) -> Option<u8> {
    match r.num {
        8..=9 => Some(r.num - 8),
        18..=27 => Some(r.num - 16),
        _ => None,
    }
}

/// A list has one to three ranges. In the numbered spelling x8-x9
/// and x18-x27 must be separate, even though s0-s11 is contiguous.
fn list(a: &Asm<'_, '_>, tokens: &[Token]) -> Option<u16> {
    let [open, inner @ .., close] = tokens else {
        return None;
    };
    if !open.is_punct(Punct::LBrace) || !close.is_punct(Punct::RBrace) {
        return None;
    }
    let fields = Cursor::new(inner).split_commas();
    let word = |t: &Token| Some(a.cx.name(t.ident()?).to_ascii_lowercase());
    let reg_number = |t: &Token, prefix: char| {
        let text = word(t)?;
        if !text.starts_with(prefix) {
            return None;
        }
        saved(reg::lookup(&text)?)
    };
    let last_saved = match fields.as_slice() {
        [[first]] if matches!(word(first)?.as_str(), "ra" | "x1") => None,
        [[first], [second]]
            if (word(first)? == "ra" && word(second)? == "s0")
                || (word(first)? == "x1" && word(second)? == "x8") =>
        {
            Some(0)
        }
        [[first], [lo, dash, hi]] if dash.is_punct(Punct::Minus) => {
            if word(first)? == "ra" && word(lo)? == "s0" {
                Some(reg_number(hi, 's').filter(|&n| n >= 1)?)
            } else if word(first)? == "x1" && word(lo)? == "x8" && word(hi)? == "x9" {
                Some(1)
            } else {
                return None;
            }
        }
        [[first], [lo, dash, hi], tail]
            if word(first)? == "x1"
                && word(lo)? == "x8"
                && dash.is_punct(Punct::Minus)
                && word(hi)? == "x9" =>
        {
            match *tail {
                [start] if word(start)? == "x18" => Some(2),
                [start, sep, end] if word(start)? == "x18" && sep.is_punct(Punct::Minus) => {
                    Some(reg_number(end, 'x').filter(|&n| n >= 3)?)
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    if last_saved.is_some_and(|r| r > 1 && isa::has(a.cx.state, Ext::E)) {
        return None;
    }
    match last_saved {
        None => Some(4),
        Some(n @ 0..=9) => Some(5 + u16::from(n)),
        // A list ending at s10 is unrepresentable. Value 15 saves
        // both s10 and s11.
        Some(11) => Some(15),
        _ => None,
    }
}

pub(crate) fn encode(a: &mut Asm<'_, '_>, name: &str, ops: &Operands<'_>) -> Option<()> {
    let word = match name {
        "jt" | "jalt" => {
            a.require(Ext::Zcmt, name)?;
            ops.arity(a.cx, name, &[1])?;
            let (lo, hi) = if name == "jt" { (0, 31) } else { (32, 255) };
            let imm = ops.imm(a.cx, 0)?;
            let index = a.constant(&imm, lo, hi, "a table jump index")?;
            0xa002 | (index as u16) << 2
        }
        "mva01s" | "mvsa01" => {
            a.require(Ext::Zcmp, name)?;
            ops.arity(a.cx, name, &[2])?;
            let first = saved(ops.xreg(a.cx, 0)?);
            let second = saved(ops.xreg(a.cx, 1)?);
            let (Some(r1 @ 0..=7), Some(r2 @ 0..=7)) = (first, second) else {
                a.error(a.span, "paired moves require saved registers s0 through s7");
                return None;
            };
            if name == "mvsa01" && r1 == r2 {
                a.error(a.span, "CM.MVSA01 requires distinct destination registers");
                return None;
            }
            let base = if name == "mvsa01" { 0xac22 } else { 0xac62 };
            base | (u16::from(r1) << 7) | (u16::from(r2) << 2)
        }
        "push" | "pop" | "popret" | "popretz" => {
            a.require(Ext::Zcmp, name)?;
            ops.arity(a.cx, name, &[2])?;
            let Some(rlist) = list(a, ops.piece(0)?) else {
                a.error(
                    ops.piece_span(0),
                    "invalid Zcmp register list, expected {ra}, {ra,s0} or a range starting at s0",
                );
                return None;
            };
            let (base, sign) = match name {
                "push" => (0xb802, -1),
                "pop" => (0xba02, 1),
                "popret" => (0xbe02, 1),
                _ => (0xbc02, 1),
            };
            let count = if rlist == 15 { 13 } else { rlist - 3 };
            let size = (count * u16::from(a.xlen / 8)).next_multiple_of(16);
            let imm = ops.imm(a.cx, 1)?;
            let amount = a.constant(&imm, -160, 160, "a stack adjustment")? * sign;
            let extra = amount - i64::from(size);
            if !(0..=48).contains(&extra) || extra % 16 != 0 {
                a.error(
                    imm.span,
                    format!(
                        "stack adjustment must be a multiple of 16 from {} to {} for this list",
                        sign * i64::from(size),
                        sign * i64::from(size + 48)
                    ),
                );
                return None;
            }
            base | (rlist << 4) | ((extra as u16 / 16) << 2)
        }
        _ => {
            a.error(a.span, format!("unknown instruction `cm.{name}`"));
            return None;
        }
    };
    a.emit_fixed(Insn::short(word));
    Some(())
}
