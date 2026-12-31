//! SME2 lookup tables. The number of output vectors determines how many
//! index bits one operation consumes and where the index field starts.

use super::operand::{Bank::*, Op, Reg, Size::*};
use super::{Encoding, extension, group::valid_group};
use Op::{IndexedPair, Lane, List, Reg as R};

pub(super) fn encode(name: &str, ops: &[Op]) -> Option<Encoding> {
    let [dest, table, indices] = ops else {
        return None;
    };
    let (d, e, len, strided) = match *dest {
        R(Reg(Z, d, e)) => (d, e, 1, false),
        List {
            first: Reg(Z, d, e),
            len,
            stride,
        } if valid_group(d, len, stride) => (d, e, len, stride != 1),
        _ => return None,
    };
    let stride_bit = u32::from(strided) << 20;
    if name == "luti6" {
        let word = match (e, len, *table, *indices) {
            (B, 1, R(Reg(Zt, _, Bare)), R(Reg(Z, n, Bare))) => 0xc0c8_4000 | n << 5,
            (
                B,
                4,
                R(Reg(Zt, _, Bare)),
                List {
                    first: Reg(Z, n @ 0..=7, Bare),
                    len: 3,
                    stride: 1,
                },
            ) => 0xc08a_0000 | stride_bit | n << 7,
            (
                H,
                4,
                List {
                    first: Reg(Z, n, H),
                    len: 2,
                    stride: 1,
                },
                IndexedPair(Reg(Z, m, Bare), idx @ 0..=1),
            ) => 0xc120_f400 | idx << 22 | m << 16 | u32::from(strided) << 11 | n << 5,
            _ => return None,
        };
        return Some((word | d, extension("sme2p3"), "+sme2p3"));
    }
    if !matches!(table, R(Reg(Zt, _, Bare))) {
        return None;
    }
    if let (
        "luti4",
        B,
        4,
        List {
            first: Reg(Z, n, Bare),
            len: 2,
            stride: 1,
        },
    ) = (name, e, len, *indices)
    {
        if !n.is_multiple_of(2) {
            return None;
        }
        let mut need = extension("sme-lutv2");
        if strided {
            for (bits, extra) in need.iter_mut().zip(extension("sme2p1")) {
                *bits |= extra;
            }
        }
        return Some((
            0xc08b_0000 | stride_bit | n << 5 | d,
            need,
            if strided {
                "+sme-lutv2 and +sme2p1"
            } else {
                "+sme-lutv2"
            },
        ));
    }
    let Lane(Reg(Z, n, Bare), index) = *indices else {
        return None;
    };
    let (base, lanes) = match name {
        "luti2" => (0xc08c_0000, 16),
        "luti4" if len != 4 || e != B => (0xc08a_0000, 8),
        _ => return None,
    };
    let size = e.predicate()?;
    if index >= lanes / len || size > 2 || (strided && size > 1) {
        return None;
    }
    let (group, shift) = match len {
        1 => (1 << 22, 14),
        2 => (1 << 14, 15),
        4 => (1 << 15, 16),
        _ => return None,
    };
    let word = base | stride_bit | group | index << shift | size << 12 | n << 5 | d;
    if strided {
        Some((word, extension("sme2p1"), "+sme2p1"))
    } else {
        Some((word, extension("sme2"), "+sme2"))
    }
}
