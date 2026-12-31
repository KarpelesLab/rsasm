//! Arm DDI 0602, ZA outer products, horizontal and vertical tile slices,
//! and the array-vector LDR and STR instructions.

use super::operand::{Bank::*, Op, Reg, Size::*};
use super::{Encoding, extension};
use Op::{Address, Indexed, Pred, Reg as R, Slice};

fn gated(word: u32, key: &'static str) -> Option<Encoding> {
    Some((word, extension(key), key))
}

pub(super) fn encode(name: &str, ops: &[Op]) -> Option<Encoding> {
    match ops {
        [a, b] if matches!(name, "mov" | "mova" | "movaz") => groups(name, *a, *b),
        [a, b] if name == "movt" => table_transfer(*a, *b),
        [
            Slice {
                reg: Reg(Za, _, D),
                w: w @ 8..=11,
                offset,
                width,
                vg,
            },
        ] if name == "zero" => {
            let base = match (width, vg) {
                (1, 2) => 0xc00c_0000,
                (1, 4) => 0xc00e_0000,
                (2, 0) => 0xc00c_8000,
                (2, 2) => 0xc00d_0000,
                (2, 4) => 0xc00d_8000,
                (4, 0) => 0xc00e_8000,
                (4, 2) => 0xc00f_0000,
                (4, 4) => 0xc00f_8000,
                _ => return None,
            };
            if *offset >= if *vg == 0 { 16 } else { 8 } {
                return None;
            }
            gated(base | (w - 8) << 13 | (offset / width), "sme2p1")
        }
        [
            R(Reg(Tile, d, dst)),
            Pred(Reg(P, pn, Bare), false),
            Pred(Reg(P, pm, Bare), false),
            R(Reg(Z, n, src)),
            rest @ ..,
        ] if *pn < 8 && *pm < 8 => {
            let fields = d | n << 5 | pn << 10 | pm << 13;
            if rest.is_empty() && matches!(name, "addha" | "addva") && dst == src {
                let (base, key) = match dst {
                    S => (0xc090_0000, "sme"),
                    D => (0xc0d0_0000, "sme-i16i64"),
                    _ => return None,
                };
                return gated(base | u32::from(name == "addva") << 16 | fields, key);
            }
            let [R(Reg(Z, m, other))] = rest else {
                return None;
            };
            if src != other {
                return None;
            }
            let (op, sub) = if let Some(op) = name.strip_suffix('s') {
                (op, 16)
            } else {
                (name.strip_suffix('a')?, 0)
            };
            let (base, key) = match (op, dst, src) {
                ("fmop", H, B) if sub == 0 => (0x80a0_0008, "sme-f8f16"),
                ("fmop", S, B) if sub == 0 => (0x80a0_0000, "sme-f8f32"),
                ("fmop", H, H) => (0x8180_0008, "sme-f16f16"),
                ("fmop", S, H) => (0x81a0_0000, "sme"),
                ("fmop", S, S) => (0x8080_0000, "sme"),
                ("fmop", D, D) => (0x80c0_0000, "sme-f64f64"),
                ("bfmop", S, H) => (0x8180_0000, "sme"),
                ("bfmop", H, H) => (0x81a0_0008, "sme-b16b16"),
                ("bmop", S, S) => (0x8080_0008, "sme2"),
                ("smop", S, H) => (0xa080_0008, "sme2"),
                ("umop", S, H) => (0xa180_0008, "sme2"),
                ("smop" | "umop" | "sumop" | "usmop", S, B) => (integer(op), "sme"),
                ("smop" | "umop" | "sumop" | "usmop", D, H) => {
                    (integer(op) | 1 << 22, "sme-i16i64")
                }
                _ => return None,
            };
            gated(base | m << 16 | fields | sub, key)
        }
        [
            Slice {
                reg: Reg(Za, _, Bare),
                width: 1,
                vg: 0,
                w,
                offset,
            },
            Address {
                base, offset: imm, ..
            },
        ] if matches!(name, "ldr" | "str")
            && (12..=15).contains(w)
            && *offset < 16
            && i64::from(*offset) == *imm =>
        {
            gated(
                0xe100_0000 | u32::from(name == "str") << 21 | (w - 12) << 13 | base << 5 | offset,
                "sme",
            )
        }
        [
            R(Reg(Zt, _, Bare)),
            Address {
                base,
                offset: 0,
                bare: true,
            },
        ] if matches!(name, "ldr" | "str") => gated(
            0xe11f_8000 | u32::from(name == "str") << 21 | base << 5,
            "sme2",
        ),
        [tile, pg, other] => {
            if matches!(name, "mov" | "mova") && matches!(other, Slice { .. }) {
                transfer(name, *other, *pg, *tile, true)
            } else {
                transfer(name, *tile, *pg, *other, false)
            }
        }
        _ => None,
    }
}

fn integer(op: &str) -> u32 {
    // First source unsigned in bit 24, second source unsigned in bit 21.
    0xa080_0000
        | u32::from(op.starts_with('u')) << 24
        | u32::from(matches!(op, "sumop" | "umop")) << 21
}

fn transfer(name: &str, tile: Op, pg: Op, other: Op, from_tile: bool) -> Option<Encoding> {
    let Slice {
        reg: Reg(dir @ (Horizontal | Vertical), tile, elem),
        w: w @ 12..=15,
        width: 1,
        vg: 0,
        offset,
    } = tile
    else {
        return None;
    };
    let size = elem.code()?;
    let count = 16 >> size;
    if offset >= count {
        return None;
    }
    // The tile and slice within it jointly occupy four bits at every size.
    let imm = tile * count + offset;
    let fields = size.min(3) << 22 | u32::from(dir == Vertical) << 15 | (w - 12) << 13;
    if matches!(name, "mov" | "mova") {
        let (Pred(Reg(P, p @ 0..=7, Bare), false), R(Reg(Z, z, e))) = (pg, other) else {
            return None;
        };
        if elem != e {
            return None;
        }
        let regs = if from_tile {
            1 << 17 | imm << 5 | z
        } else {
            z << 5 | imm
        };
        return gated(
            0xc000_0000 | fields | u32::from(elem == Q) << 16 | p << 10 | regs,
            "sme",
        );
    }
    let (store, p) = match (name, pg) {
        ("ld1b" | "ld1h" | "ld1w" | "ld1d" | "ld1q", Pred(Reg(P, p @ 0..=7, Bare), true)) => (0, p),
        ("st1b" | "st1h" | "st1w" | "st1d" | "st1q", R(Reg(P, p @ 0..=7, Bare))) => (1, p),
        _ => return None,
    };
    if name.as_bytes()[3] != b"bhwdq"[size as usize] {
        return None;
    }
    let (n, m) = match other {
        Address {
            base,
            offset: 0,
            bare: true,
        } => (base, 31),
        Indexed { base, index, shift } if shift == size => (base, index),
        _ => return None,
    };
    gated(
        0xe000_0000
            | fields
            | u32::from(elem == Q) << 24
            | store << 21
            | m << 16
            | p << 10
            | n << 5
            | imm,
        "sme",
    )
}

/// MOVT addresses a 512-bit lookup table by byte for X transfers and
/// by vector length for scalable vector transfers.
fn table_transfer(dst: Op, src: Op) -> Option<Encoding> {
    match (dst, src) {
        (Op::Lane(Reg(Zt, _, Bare), off), R(Reg(X, x, Bare)))
        | (R(Reg(X, x, Bare)), Op::Lane(Reg(Zt, _, Bare), off))
            if off < 64 && off.is_multiple_of(8) =>
        {
            let store = matches!(dst, Op::Lane(..));
            gated(
                0xc04c_03e0 | u32::from(store) << 17 | (off / 8) << 12 | x,
                "sme2",
            )
        }
        (dest, R(Reg(Z, z, Bare))) => {
            let off = match dest {
                R(Reg(Zt, _, Bare)) => 0,
                Op::TableVector(i @ 0..=3) => i,
                _ => return None,
            };
            gated(0xc04f_03e0 | off << 12 | z, "sme-lutv2")
        }
        _ => None,
    }
}

/// MOVA and its MOV alias transfer pairs and groups of four in either
/// direction. MOVAZ only reads ZA, clearing the source after the read.
fn groups(name: &str, dst: Op, src: Op) -> Option<Encoding> {
    let clear = name == "movaz";
    let read = matches!(src, Slice { .. });
    if clear && !read {
        return None;
    }
    let (za, vectors) = if read { (src, dst) } else { (dst, src) };
    let Slice {
        reg: Reg(bank, tile, elem),
        w,
        offset,
        width,
        vg,
    } = za
    else {
        return None;
    };
    let (z, len) = match vectors {
        Op::List {
            first: Reg(Z, z, e),
            len: len @ (2 | 4),
            stride: 1,
        } if e == elem && z % len == 0 => (z, len),
        R(Reg(Z, z, e)) if clear && e == elem => (z, 1),
        _ => return None,
    };
    let (base, imm) = match bank {
        Za if (8..=11).contains(&w)
            && len > 1
            && width == 1
            && offset < 8
            && (vg == 0 || vg == len) =>
        {
            // The spelling may use B/H/S/D. This transfer copies bytes
            // independent of that choice, and the size field is fixed.
            elem.predicate()?;
            (0xc004_0800 | (w - 8) << 13, offset)
        }
        Horizontal | Vertical if (12..=15).contains(&w) && vg == 0 && width == len => {
            let size = elem.code()?;
            if elem == Q && len != 1 {
                return None;
            }
            // Each of eight D tiles has one possible group of four,
            // despite a single 128-bit granule holding only two D values.
            let slots = ((16u32 >> size) / len).max(1);
            let index = offset / len;
            if index >= slots {
                return None;
            }
            let op = if len == 1 { 0xc000_0000 } else { 0xc004_0000 };
            (
                op | size.min(3) << 22
                    | u32::from(elem == Q) << 16
                    | u32::from(bank == Vertical) << 15
                    | (w - 12) << 13,
                tile * slots + index,
            )
        }
        _ => return None,
    };
    let regs = if read {
        1 << 17 | imm << 5 | z
    } else {
        z << 5 | imm
    };
    let word = base | regs | u32::from(len == 4) << 10 | u32::from(clear) << 9;
    gated(word, if clear { "sme2p1" } else { "sme2" })
}
