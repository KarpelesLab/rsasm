//! Canonical ARM64 prologues fit in the second word of a runtime function.
//! Reject any operation, register number or slot that the unwinder would
//! reconstruct differently from the packed counts.

use super::Scope;
use super::opcode::{Op, Register};
use Op::*;
use Register::*;

pub(super) fn word(size: u32, prologue: &[Op], epilogues: &[Scope<'_>]) -> Option<u32> {
    let [e] = epilogues else { return None };
    if size > 0x7ff || e.end + 1 != size {
        return None;
    }
    if e.ops != prologue && prologue.strip_suffix(&[SetFp]) != Some(e.ops) {
        return None;
    }

    // The frame chain, if present, is established after allocating all
    // local storage. The return address may be signed for a chained frame.
    let signed = prologue.first() == Some(&PacSignLr);
    let ops = &prologue[usize::from(signed)..];
    let (ops, frame, local) = match ops {
        [rest @ .., FpLr { pre: true, offset }, SetFp] => (rest, true, u32::from(*offset)),
        [
            rest @ ..,
            FpLr {
                pre: false,
                offset: 0,
            },
            SetFp,
        ] => {
            let (rest, n) = allocation(rest);
            if n == 0 {
                return None;
            }
            (rest, true, n)
        }
        _ if signed => return None,
        _ => {
            let (rest, n) = allocation(ops);
            (rest, false, n)
        }
    };

    let (int, float, lr, saved) = registers(ops)?;
    if (frame && lr) || int > 10 || float == 1 || float > 8 {
        return None;
    }
    let bytes = 8 * (int + float + u32::from(lr));
    if bytes.next_multiple_of(16) != saved
        || !local.is_multiple_of(16)
        || local + saved > 0x1ff * 16
    {
        return None;
    }
    let cr = if signed {
        2
    } else if frame {
        3
    } else {
        u32::from(lr)
    };
    Some(
        1 | size << 2
            | float.saturating_sub(1) << 13
            | int << 16
            | cr << 21
            | ((local + saved) / 16) << 23,
    )
}

fn allocation(ops: &[Op]) -> (&[Op], u32) {
    match ops {
        [rest @ .., Alloc(4080), Alloc(n)] => (rest, 4080 + n),
        [rest @ .., Alloc(n)] => (rest, *n),
        _ => (ops, 0),
    }
}

/// Return RegI, the number of saved doubles, whether LR lives in the
/// integer area, and how many bytes the initial pre-indexing allocated.
fn registers(ops: &[Op]) -> Option<(u32, u32, bool, u32)> {
    let saved = match ops {
        [] => return Some((0, 0, false, 0)),
        // There is no pre-indexed save_lrpair, so this case needs a
        // separate allocation before the store of x19 and LR.
        [Alloc(16), LrPair { reg: 19, offset: 0 }] => return Some((1, 0, true, 16)),
        [
            Save {
                pre: true, offset, ..
            },
            ..,
        ] => u32::from(*offset),
        _ => return None,
    };
    let (mut int, mut float, mut lr) = (0u32, 0u32, false);
    for (i, &op) in ops.iter().enumerate() {
        let slot = (int + float + u32::from(lr)) * 8;
        match op {
            SaveNext if float != 0 => float += 2,
            SaveNext => int += 2,
            LrPair { reg, offset }
                if !lr
                    && float == 0
                    && int.is_multiple_of(2)
                    && u32::from(reg) == 19 + int
                    && u32::from(offset) == slot =>
            {
                int += 1;
                lr = true;
            }
            Save {
                reg,
                pair,
                pre,
                offset,
            } if pre == (i == 0) && (pre || u32::from(offset) == slot) => {
                let count = 1 + u32::from(pair);
                match reg {
                    X(30) if !pair && !lr && float == 0 && int.is_multiple_of(2) => lr = true,
                    X(n) if !lr
                        && float == 0
                        && int.is_multiple_of(2)
                        && u32::from(n) == 19 + int =>
                    {
                        int += count
                    }
                    D(n) if float.is_multiple_of(2) && u32::from(n) == 8 + float => float += count,
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    Some((int, float, lr, saved))
}
