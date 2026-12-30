//! Custom Datapath Extension. Each enabled coprocessor has its own
//! feature bit. The scalar CX forms address core registers, while VCX
//! addresses one of the overlapping S, D and Q banks.

use super::register;
use crate::arch::AsmCtx;
use crate::arch::arm::encode::{arity, imm_of};
use crate::arch::arm::operand::{Operand, VecKind};
use crate::arch::arm::{Insn, cpu, cpu_data};

fn coprocessor(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    let n = if let Some(name) = op.word.as_deref().and_then(|s| s.strip_prefix('p')) {
        name.parse::<usize>().ok()
    } else {
        op.imm()
            .and_then(|e| cx.constant(e))
            .and_then(|v| usize::try_from(v).ok())
    };
    let Some(n) = n.filter(|&n| n < cpu_data::CDE_CP.len()) else {
        cx.error(op.span, "expected a CDE coprocessor p0-p7");
        return None;
    };
    if !cpu::has(cx.state, cpu_data::CDE_CP[n]) {
        cx.error(op.span, format!("p{n} needs .arch_extension cdecp{n}"));
        return None;
    }
    Some(n as u32)
}

fn immediate(cx: &mut AsmCtx<'_>, op: &Operand, bits: u32) -> Option<u32> {
    let n = imm_of(cx, op)?;
    let max = (1u32 << bits) - 1;
    if !(0..=i64::from(max)).contains(&n) {
        cx.error(
            op.span,
            format!("CDE immediate must be in the range 0 to {max}"),
        );
        return None;
    }
    Some(n as u32)
}

fn core(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    if op.word.as_deref() == Some("apsr_nzcv") {
        Some(15)
    } else {
        register(cx, op)
    }
}

pub(super) fn assemble(cx: &mut AsmCtx<'_>, ins: &Insn<'_>, name: &str) -> Option<u32> {
    let vector = name.starts_with('v');
    let accum = name.ends_with('a');
    let dual = name.contains('d');
    let count = usize::from(name.as_bytes()[2 + usize::from(vector)] - b'0');
    arity(cx, ins, &[count + 2 + usize::from(dual)])?;
    if (ins.in_it || ins.cond_written) && (vector || !accum) {
        cx.error(
            ins.span,
            "only accumulating CX instructions may use an IT condition",
        );
        return None;
    }
    let cp = coprocessor(cx, &ins.ops[0])?;
    let regs = &ins.ops[1..ins.ops.len() - 1];
    let imm = &ins.ops[ins.ops.len() - 1];
    let bits = if vector {
        vcx(cx, regs, imm)?
    } else {
        scalar(cx, regs, imm, dual)?
    };
    Some(bits | (cp << 8) | (u32::from(accum) << 28))
}

fn scalar(cx: &mut AsmCtx<'_>, regs: &[Operand], imm: &Operand, dual: bool) -> Option<u32> {
    let rd = core(cx, &regs[0])?;
    let src = if dual {
        if rd > 10 || rd % 2 != 0 || regs[1].reg().map(u32::from) != Some(rd + 1) {
            cx.error(
                regs[0].span.to(regs[1].span),
                "CX doubleword destinations must be a consecutive even/odd pair from r0-r11",
            );
            return None;
        }
        &regs[2..]
    } else {
        &regs[1..]
    };
    let op = match src {
        [] => {
            let n = immediate(cx, imm, 13)?;
            (rd << 12) | ((n & 0x1f80) << 9) | ((n & 64) << 1) | (n & 63)
        }
        [rn] => {
            let n = immediate(cx, imm, 9)?;
            0x0040_0000
                | (rd << 12)
                | (core(cx, rn)? << 16)
                | ((n & 0x180) << 13)
                | ((n & 64) << 1)
                | (n & 63)
        }
        [rn, rm] => {
            // CX3 places the destination in the low nibble.
            let n = immediate(cx, imm, 6)?;
            0x0080_0000
                | rd
                | (core(cx, rn)? << 16)
                | (core(cx, rm)? << 12)
                | ((n & 56) << 17)
                | ((n & 4) << 5)
                | ((n & 3) << 4)
        }
        _ => unreachable!(),
    };
    Some(0xee00_0000 | op | (u32::from(dual) << 6))
}

fn vcx(cx: &mut AsmCtx<'_>, regs: &[Operand], imm: &Operand) -> Option<u32> {
    let Some(kind) = regs[0].vec().map(|v| v.kind) else {
        cx.error(regs[0].span, "expected an S, D or Q register");
        return None;
    };
    let vector = kind == VecKind::Q;
    if !cpu::has(cx.state, cpu_data::MVE) && (vector || !cpu::has_all(cx.state, cpu_data::V8M_FP)) {
        cx.error(
            regs[0].span,
            if vector {
                "VCX with Q registers requires MVE"
            } else {
                "VCX with S or D registers requires MVE or ARMv8-M floating point"
            },
        );
        return None;
    }
    // Number the bank as S registers. The low bit goes to the single
    // extension bit, leaving the upper four bits in the register slot.
    let stride = match kind {
        VecKind::S => 1,
        VecKind::D => 2,
        VecKind::Q => 4,
    };
    let mut word = 0xec00_0000 | (u32::from(vector) << 6) | (u32::from(kind == VecKind::D) << 24);
    for (i, op) in regs.iter().enumerate() {
        let Some(v) = op
            .vec()
            .filter(|v| v.kind == kind && v.lane.is_none() && !v.all && v.n * stride < 32)
        else {
            cx.error(
                op.span,
                format!(
                    "expected a whole {0}0-{0}{1} register",
                    kind.letter(),
                    31 / stride
                ),
            );
            return None;
        };
        let n = u32::from(v.n * stride);
        let (shift, ext) = match i {
            0 => (12, 22),
            1 if regs.len() == 3 => (16, 7),
            _ => (0, 5),
        };
        word |= ((n >> 1) << shift) | ((n & 1) << ext);
    }
    // Q forms can reuse the precision bit for an extra immediate bit.
    let extra = u32::from(vector);
    let op = match regs.len() {
        1 => {
            let n = immediate(cx, imm, 11 + extra)?;
            0x0020_0000 | (n & 63) | ((n & 64) << 1) | ((n & 0x780) << 9) | ((n & 0x800) << 13)
        }
        2 => {
            let n = immediate(cx, imm, 6 + extra)?;
            0x0030_0000 | ((n & 1) << 4) | ((n & 2) << 6) | ((n & 60) << 14) | ((n & 64) << 18)
        }
        3 => {
            let n = immediate(cx, imm, 3 + extra)?;
            0x0080_0000 | ((n & 1) << 4) | ((n & 6) << 19) | ((n & 8) << 21)
        }
        _ => unreachable!(),
    };
    Some(word | op)
}
