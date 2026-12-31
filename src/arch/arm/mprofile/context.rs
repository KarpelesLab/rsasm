//! Register clearing and memory transfers of the ARMv8.1-M context.

use super::{instruction, register};
use crate::arch::AsmCtx;
use crate::arch::arm::operand::{Index, MemOffset, Operand, OperandKind, Parser, VecKind};
use crate::arch::arm::{Insn, Width, cpu, cpu_data, reg};
use crate::cursor::Cursor;
use crate::lexer::Punct;
use crate::section::Variant;

fn keyword(p: &Parser<'_, '_>, cur: &Cursor<'_>, name: &str) -> bool {
    cur.peek()
        .ident()
        .is_some_and(|n| p.cx.name(n).eq_ignore_ascii_case(name))
}

/// APSR occupies the PC position in a CLRM mask and may appear anywhere.
fn core_list(p: &mut Parser<'_, '_>, cur: &mut Cursor<'_>) -> Option<OperandKind> {
    let mut mask = 0u16;
    loop {
        if keyword(p, cur, "apsr") {
            cur.advance();
            mask |= 1 << 15;
        } else {
            let start = p.parse_one(cur)?;
            let lo = register(p.cx, &start)?;
            let mut hi = lo;
            if cur.eat_punct(Punct::Minus).is_some() {
                let end = p.parse_one(cur)?;
                hi = register(p.cx, &end)?;
                if hi < lo || end.writeback {
                    p.cx.error(end.span, "expected an ascending core register range");
                    return None;
                }
            }
            if start.writeback || (lo..=hi).contains(&u32::from(reg::SP)) {
                p.cx.error(start.span, "expected r0-r12, lr or APSR in a CLRM list");
                return None;
            }
            for r in lo..=hi {
                mask |= 1 << r;
            }
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            break;
        }
    }
    Some(OperandKind::List { mask, user: false })
}

fn scalar(p: &mut Parser<'_, '_>, cur: &mut Cursor<'_>) -> Option<(VecKind, u8)> {
    let op = p.parse_one(cur)?;
    if let Some(v) = op.vec()
        && !op.writeback
        && v.lane.is_none()
        && !v.all
        && (v.kind == VecKind::S || (v.kind == VecKind::D && v.n < 16))
    {
        return Some((v.kind, v.n));
    }
    p.cx.error(op.span, "expected s0-s31, d0-d15 or VPR");
    None
}

/// A contiguous S or D range may precede VPR. Both comma-separated
/// registers and subranges may contribute to the same run.
fn vector_list(p: &mut Parser<'_, '_>, cur: &mut Cursor<'_>) -> Option<OperandKind> {
    let (kind, first) = scalar(p, cur)?;
    let mut last = first;
    loop {
        if cur.eat_punct(Punct::Minus).is_some() {
            let span = cur.peek().span;
            let (bank, n) = scalar(p, cur)?;
            if bank != kind || n < last {
                p.cx.error(span, "expected an ascending range in one register bank");
                return None;
            }
            last = n;
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            p.cx.error(
                cur.peek().span,
                "VSCCLRM requires VPR at the end of the list",
            );
            return None;
        }
        if keyword(p, cur, "vpr") {
            cur.advance();
            break;
        }
        let span = cur.peek().span;
        let (bank, n) = scalar(p, cur)?;
        if bank != kind || n != last + 1 {
            p.cx.error(span, "expected consecutive registers from one bank");
            return None;
        }
        last = n;
    }
    Some(OperandKind::VecList {
        kind,
        first,
        count: last - first + 1,
        lane: None,
        spaced: false,
        all: false,
        degenerate: false,
    })
}

pub(in crate::arch::arm) fn parse_clear(
    p: &mut Parser<'_, '_>,
    cur: &mut Cursor<'_>,
    name: &str,
) -> Option<Vec<Operand>> {
    let start = cur.peek().span;
    if cur.eat_punct(Punct::LBrace).is_none() || cur.check_punct(Punct::RBrace) {
        p.cx.error(start, "expected a nonempty register list in braces");
        return None;
    }
    let kind = if name == "clrm" {
        Some(core_list(p, cur)?)
    } else if keyword(p, cur, "vpr") {
        cur.advance();
        None
    } else {
        Some(vector_list(p, cur)?)
    };
    let last = cur.peek().span;
    if cur.eat_punct(Punct::RBrace).is_none() || !cur.at_end() {
        p.cx.error(last, "expected `}` at the end of the register list");
        return None;
    }
    Some(
        kind.into_iter()
            .map(|kind| Operand {
                kind,
                span: start.to(last),
                word: None,
                writeback: false,
            })
            .collect(),
    )
}

pub(super) fn clear(ins: &Insn<'_>) -> u32 {
    match ins.ops.first().map(|op| &op.kind) {
        Some(OperandKind::List { mask, .. }) => 0xe89f_0000 | u32::from(*mask),
        Some(OperandKind::VecList {
            kind, first, count, ..
        }) => {
            let start = u32::from(*first);
            let count = u32::from(*count);
            if *kind == VecKind::S {
                0xec9f_0a00 | ((start & 1) << 22) | ((start >> 1) << 12) | count
            } else {
                0xec9f_0b00 | (start << 12) | (count << 1)
            }
        }
        // With VPR alone, GNU as uses the empty D range.
        None => 0xec9f_0b00,
        _ => unreachable!(),
    }
}

/// The system register form has a 7-bit displacement in words and a
/// 4-bit selector split across bit 22 and bits 15:13.
pub(in crate::arch::arm) fn transfer(
    cx: &mut AsmCtx<'_>,
    ins: &Insn<'_>,
    load: bool,
) -> Option<Vec<Variant>> {
    if !cpu::has(cx.state, cpu_data::V8_1M_MAIN)
        || ins.width == Width::Narrow
        || ins.text.split_once('.').is_some_and(|(_, s)| s != "w")
    {
        cx.error(
            ins.span,
            "system-register memory transfers require ARMv8.1-M Mainline and no type suffix",
        );
        return None;
    }
    let [sys, addr] = ins.ops else {
        cx.error(ins.span, "expected a system register and an address");
        return None;
    };
    let sel = match sys.word.as_deref() {
        Some("fpscr") => 1,
        Some("fpscr_nzcvqc") => 2,
        Some("vpr") => 12,
        Some("p0") => 13,
        Some("fpcxtns" | "fpcxt_ns") => 14,
        Some("fpcxts" | "fpcxt_s") => 15,
        _ => {
            cx.error(
                sys.span,
                "expected FPSCR, FPSCR_NZCVQC, VPR, P0, FPCXT_NS or FPCXT_S",
            );
            return None;
        }
    };
    let OperandKind::Mem(m) = addr.kind else {
        cx.error(addr.span, "expected a bracketed memory address");
        return None;
    };
    if m.base == reg::PC || m.align.is_some() {
        cx.error(
            addr.span,
            "expected a base other than PC and no alignment suffix",
        );
        return None;
    }
    let offset = match m.offset {
        MemOffset::None => 0,
        MemOffset::Imm(n) if (-508..=508).contains(&n) && n % 4 == 0 => n,
        _ => {
            cx.error(
                addr.span,
                "expected a multiple of 4 in the range -508 to 508",
            );
            return None;
        }
    };
    let word = 0xec00_0f80
        | (u32::from(m.index != Index::PostIndex) << 24)
        | (u32::from(offset >= 0) << 23)
        | ((sel & 8) << 19)
        | (u32::from(m.index != Index::Offset) << 21)
        | (u32::from(load) << 20)
        | (u32::from(m.base) << 16)
        | ((sel & 7) << 13)
        | (offset.unsigned_abs() as u32 >> 2);
    Some(vec![instruction(word)])
}
