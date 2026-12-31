//! Arithmetic with multiple vectors, array accumulators and matrix tiles.
//!
//! Keep feature requirements and tied operands per encoding. For example,
//! a group in an indexed multiply is aligned, but the corresponding group
//! with an unindexed third operand can start at any Z register and wrap.

use super::Encoding;
use super::forms::{FORMS, GATES, NAMES};
use super::operand::{Bank, Op, Reg, Size};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Field {
    End,
    Array1x4,
    Array2x2,
    Array2x4,
    Array3x2,
    Array3,
    Array3Vgx4,
    Tile,
    Zd,
    Zn,
    Zm,
    LowZm,
    LowZm17,
    EvenLowZn,
    EvenHighZm,
    LowPair,
    HighPair,
    Dst2,
    Dst4,
    Src2,
    Src4,
    Rhs2,
    Rhs4,
    Consecutive,
    Tied,
    Control,
    Lane1,
    Lane2,
    Lane2At3,
    Lane3At1,
    Lane3At2,
    Lane3At3,
    Lane3At10,
    Lane4At1,
    Lane4At2,
    Lane4At3,
    Lane4At10,
    Shift3,
    Shift4,
    ShiftWide,
    ShiftNarrow,
}

use Field::*;

/// Fixed bits, feature index, vector group size (0 if absent), operands.
pub(super) struct Form(pub u32, pub u8, pub u8, pub [(Field, Size); 4]);

pub(super) fn forms(name: &str) -> Option<&'static [Form]> {
    let i = NAMES.binary_search_by(|entry| entry.0.cmp(name)).ok()?;
    let (_, start, count) = NAMES[i];
    Some(&FORMS[usize::from(start)..usize::from(start + count)])
}

pub(super) fn encode(name: &str, ops: &[Op]) -> Option<Encoding> {
    if ops.len() > 4 {
        return None;
    }
    for Form(base, gate, group, fields) in forms(name)? {
        if fields.get(ops.len()).is_some_and(|p| p.0 != End) {
            continue;
        }
        let result = fields
            .iter()
            .zip(ops)
            .try_fold(*base, |word, (&(field, elem), &op)| {
                let bits = match field {
                    Tied => (op == ops[0]).then_some(0)?,
                    Shift3 | Shift4 | ShiftWide | ShiftNarrow => shift(field, fields[0].1, op)?,
                    _ => operand(field, elem, u32::from(*group), op)?,
                };
                Some(word | bits)
            });
        if let Some(word) = result {
            return Some((word, GATES[usize::from(*gate)], ""));
        }
    }
    None
}

fn operand(field: Field, elem: Size, group: u32, op: Op) -> Option<u32> {
    use Bank::{Z, Za};
    match op {
        Op::Reg(Reg(Bank::Tile, t, e)) if field == Tile && e == elem => Some(t),
        Op::Reg(Reg(Z, r, e)) if e == elem => match field {
            Zd => Some(r),
            Zn => Some(r << 5),
            Zm => Some(r << 16),
            LowZm if r < 16 => Some(r << 16),
            LowZm17 if r < 16 => Some(r << 17),
            EvenLowZn if r < 16 && r % 2 == 0 => Some(r << 5),
            EvenHighZm if r >= 16 && r % 2 == 0 => Some((r - 16) << 16),
            _ => None,
        },
        Op::List {
            first: Reg(Z, r, e),
            len,
            stride: 1,
        } if e == elem => {
            if field == Consecutive {
                return (len == group).then_some(r << 5);
            }
            if !r.is_multiple_of(len) {
                return None;
            }
            match (field, len) {
                (Dst2, 2) | (Dst4, 4) => Some(r),
                (Src2, 2) | (Src4, 4) => Some(r << 5),
                (Rhs2, 2) | (Rhs4, 4) => Some(r << 16),
                (LowPair, 2) if r < 16 => Some(r << 5),
                (HighPair, 2) if r >= 16 => Some((r - 16) << 16),
                _ => None,
            }
        }
        Op::Slice {
            reg: Reg(Za, _, e),
            w: w @ 8..=11,
            offset,
            width,
            vg,
        } if e == elem => {
            // Array arithmetic uses W8..W11. A range is aligned to its
            // width and only its starting group is encoded. FVDOTB/T has
            // two vector sources but four destination vectors, so VGx4
            // cannot be inferred there.
            if (vg != 0 && vg != group) || (field == Array3Vgx4 && vg != 4) {
                return None;
            }
            let limit = match (field, width) {
                (Array1x4, 4) => 2,
                (Array2x2, 2) | (Array2x4, 4) => 4,
                (Array3x2, 2) | (Array3 | Array3Vgx4, 1) => 8,
                _ => return None,
            };
            let index = offset / width;
            (index < limit).then_some((w - 8) << 13 | index)
        }
        Op::Lane(Reg(Z, r, e), i) if e == elem => lane(field, r, i),
        _ => None,
    }
}

/// Bits of the indexed source are split around the accumulator index
/// and register fields. All single-vector arithmetic sources here use
/// Z0..Z15. TMOP instead selects a control segment from two banks.
fn lane(field: Field, r: u32, i: u32) -> Option<u32> {
    if field == Control {
        return (matches!(r,20..=23|28..=31) && i < 4)
            .then_some((r & 8) << 9 | (r & 3) << 10 | i << 4);
    }
    if r >= 16 {
        return None;
    }
    let bits = match field {
        Lane1 if i < 2 => i << 10,
        Lane2 if i < 4 => i << 10,
        Lane2At3 if i < 4 => (i >> 1) << 10 | (i & 1) << 3,
        Lane3At1 if i < 8 => (i >> 2) << 10 | (i & 3) << 1,
        Lane3At2 if i < 8 => (i >> 1) << 10 | (i & 1) << 2,
        Lane3At3 if i < 8 => (i >> 1) << 10 | (i & 1) << 3,
        Lane3At10 if i < 8 => (i >> 2) << 15 | (i & 3) << 10,
        Lane4At1 if i < 16 => (i >> 2) << 10 | (i & 3) << 1,
        Lane4At2 if i < 16 => (i >> 2) << 10 | (i & 3) << 2,
        Lane4At3 if i < 16 => (i >> 3) << 15 | ((i >> 1) & 3) << 10 | (i & 1) << 3,
        Lane4At10 if i < 16 => (i >> 3) << 15 | (i & 7) << 10,
        _ => return None,
    };
    Some(r << 16 | bits)
}

fn shift(field: Field, dest: Size, op: Op) -> Option<u32> {
    let Op::Shift(n) = op else { return None };
    // The four-vector narrowing shift takes the source width. The
    // two-vector forms are limited to the destination width.
    let width = (if field == ShiftWide { 32 } else { 8 }) << dest.predicate()?;
    if n == 0 || n > width {
        return None;
    }
    let imm = 2 * width - n;
    match field {
        Shift3 => Some((imm & 7) << 16),
        Shift4 => Some((imm & 15) << 16),
        ShiftNarrow => Some(imm << 16),
        ShiftWide => Some((imm >> 5) << 22 | (imm & 31) << 16),
        _ => None,
    }
}
