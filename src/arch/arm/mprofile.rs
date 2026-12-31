//! M-profile instructions specific to Thumb. The mnemonic table already
//! supplies the feature tests, including MVE for tail predication.

mod cde;
pub(super) mod context;

use super::encode::{arity, imm_of, odd_addend, reg_of};
use super::insn::{AL, condition};
use super::operand::Operand;
use super::{Insn, reg, reloc};
use crate::arch::AsmCtx;
use crate::expr::{BinOp, ExprKind, ExprRef};
use crate::section::{Fixup, FixupKind, Variant};

pub(super) const NAMES: &[&str] = &[
    "dls", "wls", "le", "lctp", "letp", "dlstp.8", "dlstp.16", "dlstp.32", "dlstp.64", "wlstp.8",
    "wlstp.16", "wlstp.32", "wlstp.64", "csel", "csinc", "csinv", "csneg", "cset", "csetm", "cinc",
    "cinv", "cneg", "bf", "bfl", "bfx", "bflx", "bfcsel", "cx1", "cx1a", "cx1d", "cx1da", "cx2",
    "cx2a", "cx2d", "cx2da", "cx3", "cx3a", "cx3d", "cx3da", "vcx1", "vcx1a", "vcx2", "vcx2a",
    "vcx3", "vcx3a", "asrl", "lsll", "lsrl", "sqrshrl", "uqrshll", "uqshll", "urshrl", "srshrl",
    "sqshll", "uqrshl", "sqrshr", "uqshl", "urshr", "srshr", "sqshl", "clrm", "vscclrm",
];

/// A 32-bit Thumb opcode in manual order, emitted high halfword first.
pub(super) fn instruction(word: u32) -> Variant {
    Variant::new(word.rotate_left(16).to_le_bytes().to_vec())
}

pub(super) fn assemble(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, at: u16) -> Option<Vec<Variant>> {
    let name = NAMES[at as usize];
    if matches!(name, "clrm" | "vscclrm") {
        return Some(vec![instruction(context::clear(ins))]);
    }
    if name.starts_with("cx") || name.starts_with("vcx") {
        return Some(vec![instruction(cde::assemble(cx, ins, name)?)]);
    }
    if let Some((base, count)) = shift_form(name) {
        return Some(vec![instruction(scalar_shift(cx, ins, name, base, count)?)]);
    }
    if (ins.in_it || ins.cond_written) && !matches!(name, "lctp" | "bf" | "bfl" | "bfx" | "bflx") {
        cx.error(ins.span, format!("`{name}` cannot be predicated"));
        return None;
    }
    let v = match name {
        "lctp" => {
            arity(cx, ins, &[0])?;
            instruction(0xf00f_e001)
        }
        "le" | "letp" => loop_end(cx, ins, name == "letp")?,
        "bf" | "bfl" | "bfx" | "bflx" | "bfcsel" => branch_future(cx, ins, name)?,
        _ if name.starts_with('c') => instruction(select(cx, ins, name)?),
        _ => loop_start(cx, ins, name)?,
    };
    Some(vec![v])
}

pub(super) fn register(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    match reg_of(cx, op)? {
        reg::SP | reg::PC => {
            cx.error(op.span, "expected r0-r12 or lr");
            None
        }
        r => Some(u32::from(r)),
    }
}

pub(super) fn even(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    let n = register(cx, op)?;
    if n % 2 != 0 {
        cx.error(op.span, "expected an even-numbered core register");
        return None;
    }
    Some(n)
}

pub(super) fn odd(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    let n = register(cx, op)?;
    if n % 2 != 1 {
        cx.error(op.span, "expected an odd register r1-r11");
        return None;
    }
    Some(n)
}

fn shift_form(name: &str) -> Option<(u32, usize)> {
    let shift = match name {
        "lsll" => (0xea50_000d, 3),
        "lsrl" => (0xea50_001f, 3),
        "asrl" => (0xea50_002d, 3),
        "uqrshll" => (0xea51_000d, 4),
        "sqrshrl" => (0xea51_002d, 4),
        "uqshll" => (0xea51_000f, 3),
        "urshrl" => (0xea51_001f, 3),
        "srshrl" => (0xea51_002f, 3),
        "sqshll" => (0xea51_003f, 3),
        "uqrshl" => (0xea50_000d, 2),
        "sqrshr" => (0xea50_002d, 2),
        "uqshl" => (0xea50_000f, 2),
        "urshr" => (0xea50_001f, 2),
        "srshr" => (0xea50_002f, 2),
        "sqshl" => (0xea50_003f, 2),
        _ => return None,
    };
    Some(shift)
}

/// The long shifts take an even low register and an odd high register.
/// Short shifts encode 15 in the high register field.
fn scalar_shift(
    cx: &mut AsmCtx<'_>,
    ins: &Insn<'_>,
    name: &str,
    base: u32,
    count: usize,
) -> Option<u32> {
    arity(cx, ins, &[count])?;
    let (lo, hi) = if count == 2 {
        (register(cx, &ins.ops[0])?, 15)
    } else {
        (even(cx, &ins.ops[0])?, odd(cx, &ins.ops[1])?)
    };
    let mut word = base | (lo << 16) | (hi << 8);
    if count == 4 {
        word |= match imm_of(cx, &ins.ops[2])? {
            48 => 1 << 7,
            64 => 0,
            _ => {
                cx.error(ins.ops[2].span, "expected a saturation width of 48 or 64");
                return None;
            }
        };
    }
    let by = &ins.ops[count - 1];
    if matches!(name, "uqrshll" | "sqrshrl" | "uqrshl" | "sqrshr")
        || (matches!(name, "lsll" | "asrl") && by.reg().is_some())
    {
        let rm = register(cx, by)?;
        if rm == lo || rm == hi {
            cx.error(
                by.span,
                "the shift count must differ from the destination registers",
            );
            return None;
        }
        Some(word | (rm << 12))
    } else {
        let n = imm_of(cx, by)?;
        if !(1..=32).contains(&n) {
            cx.error(by.span, "expected a shift in the range 1 to 32");
            return None;
        }
        let n = n as u32;
        Some(word | ((n & 28) << 10) | ((n & 3) << 6) | 2)
    }
}

fn source(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    if op.word.as_deref() == Some("zr") {
        Some(15)
    } else {
        register(cx, op)
    }
}

fn cond(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    match op.word.as_deref().and_then(condition) {
        Some(c) if c < AL => Some(u32::from(c)),
        _ => {
            cx.error(op.span, "expected a condition other than al");
            None
        }
    }
}

fn select(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, name: &str) -> Option<u32> {
    let op = match name {
        "csel" => 0,
        "csinc" | "cinc" | "cset" => 1,
        "csinv" | "cinv" | "csetm" => 2,
        "csneg" | "cneg" => 3,
        _ => unreachable!(),
    };
    // The aliases duplicate the input (or use ZR twice) and reverse
    // the condition, so the arithmetic applies when it holds.
    let (rn, rm, cc) = match name {
        "cset" | "csetm" => {
            arity(cx, ins, &[2])?;
            (15, 15, cond(cx, &ins.ops[1])? ^ 1)
        }
        "cinc" | "cinv" | "cneg" => {
            arity(cx, ins, &[3])?;
            let rn = source(cx, &ins.ops[1])?;
            (rn, rn, cond(cx, &ins.ops[2])? ^ 1)
        }
        _ => {
            arity(cx, ins, &[4])?;
            (
                source(cx, &ins.ops[1])?,
                source(cx, &ins.ops[2])?,
                cond(cx, &ins.ops[3])?,
            )
        }
    };
    let rd = register(cx, &ins.ops[0])?;
    Some(0xea50_8000 | (rn << 16) | (op << 12) | (rd << 8) | (cc << 4) | rm)
}

fn expect_lr(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<()> {
    if op.reg() != Some(reg::LR) {
        cx.error(op.span, "expected lr as the loop counter");
        return None;
    }
    Some(())
}

fn target(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<ExprRef> {
    op.imm().or_else(|| {
        cx.error(op.span, "expected a branch target or byte displacement");
        None
    })
}

/// These instructions take a constant as a byte displacement, but a
/// symbolic target as an address relative to PC (instruction + 4).
fn offset(cx: &mut AsmCtx<'_>, op: &Operand, mut kind: FixupKind) -> Option<Fixup> {
    let expr = target(cx, op)?;
    if kind.reloc != 0 && odd_addend(cx, expr) {
        cx.error(op.span, "branch displacement must be a multiple of 2 bytes");
        return None;
    }
    if cx.constant(expr).is_some() {
        kind.pcrel = false;
        kind.adjust = 0;
    }
    Some(Fixup {
        offset: 0,
        expr,
        kind,
        span: op.span,
    })
}

/// In both the loop and branch-future encodings, bit 1 of the byte
/// displacement sits above bits 11:2. Scatter sees halfwords in memory order.
fn low_offset(v: u64) -> u64 {
    (((v & 2) << 10) | ((v & 0xffc) >> 1)) << 16
}

fn loop_start(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, name: &str) -> Option<Variant> {
    let while_loop = name.starts_with('w');
    arity(cx, ins, if while_loop { &[3] } else { &[2] })?;
    expect_lr(cx, &ins.ops[0])?;
    let rn = register(cx, &ins.ops[1])?;
    let size = match name.split_once('.').map(|(_, t)| t) {
        Some("8") => 0,
        Some("16") => 1,
        Some("32") => 2,
        Some("64") => 3,
        None => 4,
        _ => unreachable!(),
    };
    let base = if while_loop { 0xf000_c001 } else { 0xf000_e001 };
    let mut v = instruction(base | (size << 20) | (rn << 16));
    if while_loop {
        let kind = FixupKind::pcrel(4, 4)
            .with_field(13, 2)
            .with_limits(2, 4094)
            .with_range_hint("loop exit must be 2 to 4094 bytes forward from PC")
            .scatter(|w, v| w | low_offset(v as u64));
        v.fixups.push(offset(cx, &ins.ops[2], kind)?);
    }
    Some(v)
}

fn loop_end(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, tail: bool) -> Option<Variant> {
    arity(cx, ins, if tail { &[2] } else { &[1, 2] })?;
    let (base, op) = if ins.ops.len() == 1 {
        (0xf02f_c001, &ins.ops[0])
    } else {
        expect_lr(cx, &ins.ops[0])?;
        (if tail { 0xf01f_c001 } else { 0xf00f_c001 }, &ins.ops[1])
    };
    let mut v = instruction(base);
    let kind = FixupKind::pcrel(4, 4)
        .with_field(13, 2)
        .with_limits(-4094, -2)
        .with_range_hint("loop start must be 2 to 4094 bytes backward from PC")
        .scatter(|w, v| w | low_offset(v.unsigned_abs()));
    v.fixups.push(offset(cx, op, kind)?);
    Some(v)
}

fn branch_future(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, name: &str) -> Option<Variant> {
    arity(cx, ins, if name == "bfcsel" { &[4] } else { &[2] })?;
    let (base, bits, reloc) = match name {
        "bf" => (0xf040_e001, 17, reloc::THM_BF16),
        "bfl" => (0xf000_c001, 19, reloc::THM_BF18),
        "bfcsel" => (
            0xf000_e001 | (cond(cx, &ins.ops[3])? << 18),
            13,
            reloc::THM_BF12,
        ),
        "bfx" | "bflx" => {
            let base = if name == "bfx" {
                0xf060_e001
            } else {
                0xf070_e001
            };
            (base | (register(cx, &ins.ops[1])? << 16), 0, 0)
        }
        _ => unreachable!(),
    };
    let mut v = instruction(base);
    let location = FixupKind::pcrel(4, 4)
        .with_field(6, 2)
        .with_limits(2, 30)
        .with_range_hint("branch location must be 2 to 30 bytes forward from PC")
        .scatter(|w, v| w | ((v as u64 & 0x1e) << 6));
    let first = offset(cx, &ins.ops[0], location)?;
    let first_expr = first.expr;
    v.fixups.push(first);
    if bits != 0 {
        let kind = FixupKind::pcrel(4, 4)
            .with_field(bits, 2)
            .with_reloc(reloc)
            .with_addend_limits(-(1 << (bits - 1)), (1 << (bits - 1)) - 2)
            .scatter(match bits {
                13 => |w, v| w | low_offset(v as u64) | ((v as u64 >> 12) & 1),
                17 => |w, v| w | low_offset(v as u64) | ((v as u64 >> 12) & 31),
                _ => |w, v| w | low_offset(v as u64) | ((v as u64 >> 12) & 127),
            });
        v.fixups.push(offset(cx, &ins.ops[1], kind)?);
    }
    if name == "bfcsel" {
        // BFCSEL stores only the distance between the two branch
        // locations. Keeping it as a difference lets layout decide it
        // after any intervening instructions have widened.
        let op = &ins.ops[2];
        let second = target(cx, op)?;
        if cx.constant(first_expr).is_some() != cx.constant(second).is_some() {
            cx.error(
                op.span,
                "both branch locations must be addresses or both displacements",
            );
            return None;
        }
        let expr = cx
            .exprs
            .alloc(ExprKind::Binary(BinOp::Sub, second, first_expr), op.span);
        let kind = FixupKind::data(4)
            .with_field(3, 2)
            .with_limits(2, 4)
            .with_range_hint("branch locations must differ by 2 or 4 bytes")
            .scatter(|w, v| w | if v == 4 { 2 } else { 0 });
        v.fixups.push(Fixup {
            offset: 0,
            expr,
            kind,
            span: op.span,
        });
    }
    Some(v)
}
