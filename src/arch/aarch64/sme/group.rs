//! Consecutive and strided register groups in SVE and SME.
//!
//! Arm DDI 0602 calls these forms "multiple registers" and "strided
//! registers". The latter stay within one half of the vector register file.

use super::operand::{Bank::*, Op, Reg, Size::*};
use super::{Encoding, cpu, extension};
use Op::{Address, Indexed, Lane, List, Pred, Reg as R};

/// The consecutive forms omit the low bits of the first register number.
/// For strided forms bit 4 selects the bank and the low bits select a
/// column of two or four registers within that bank.
pub(super) fn valid_group(first: u32, len: u32, stride: u32) -> bool {
    match (len, stride) {
        (2 | 4, 1) => first.is_multiple_of(len),
        (2, 8) | (4, 4) => first % 16 < stride,
        _ => false,
    }
}

pub(super) fn encode(name: &str, ops: &[Op]) -> Option<Encoding> {
    let [
        List {
            first: Reg(Z, d, e),
            len,
            stride,
        },
        rest @ ..,
    ] = ops
    else {
        return None;
    };
    let (d, len, stride) = (*d, *len, *stride);
    if !valid_group(d, len, stride) {
        return None;
    }
    let four = u32::from(len == 4);
    match (name, rest) {
        ("sel", [R(Reg(Pn, p @ 8..=15, Bare)), n, m]) if stride == 1 => {
            let source = |op: &Op| match op {
                List {
                    first: Reg(Z, z, s),
                    len: l,
                    stride: 1,
                } if s == e && *l == len && z.is_multiple_of(len) => Some(*z),
                _ => None,
            };
            let word = 0xc120_8000
                | e.predicate()? << 22
                | source(m)? << 16
                | four << 16
                | (p - 8) << 10
                | source(n)? << 5
                | d;
            Some((word, extension("sme2"), "+sme2"))
        }
        ("aesd" | "aese" | "aesdimc" | "aesemc", [src, Lane(Reg(Z, m, Q), index @ 0..=3)])
            if stride == 1 && *e == B && *src == ops[0] =>
        {
            let word = 0x4522_e800
                | index << 19
                | four << 18
                | u32::from(name.ends_with("mc")) << 16
                | u32::from(name.starts_with("aesd")) << 10
                | m << 5
                | d;
            Some((word, extension("sve-aes2"), "+sve-aes2"))
        }
        ("pmlal" | "pmull", [R(Reg(Z, n, D)), R(Reg(Z, m, D))])
            if len == 2 && stride == 1 && *e == Q =>
        {
            let word = 0x4520_f800 | m << 16 | u32::from(name == "pmlal") << 10 | n << 5 | d;
            Some((word, extension("sve-aes2"), "+sve-aes2"))
        }
        (_, [pg, addr]) => memory(name, Reg(Z, d, *e), len, stride, *pg, *addr),
        _ => None,
    }
}

fn memory(
    name: &str,
    Reg(_, d, elem): Reg,
    len: u32,
    stride: u32,
    pg: Op,
    addr: Op,
) -> Option<Encoding> {
    let (store, p) = match (name.as_bytes(), pg) {
        ([b'l', b'd', ..], Pred(Reg(Pn, p @ 8..=15, Bare), true)) => (0, p),
        ([b's', b't', ..], R(Reg(Pn, p @ 8..=15, Bare))) => (1, p),
        _ => return None,
    };
    let size = elem.predicate()?;
    let nt = match &name.as_bytes()[2..] {
        [b'1', suffix] if *suffix == b"bhwd"[size as usize] => false,
        [b'n', b't', b'1', suffix] if *suffix == b"bhwd"[size as usize] => true,
        _ => return None,
    };
    let addressing = match addr {
        Address { base, offset, .. } => {
            // The signed imm4 counts entire register groups.
            let scale = i64::from(len);
            if offset % scale != 0 || !(-8..8).contains(&(offset / scale)) {
                return None;
            }
            1 << 22 | ((offset / scale) as u32 & 15) << 16 | base << 5
        }
        Indexed { base, index, shift } if shift == size => index << 16 | base << 5,
        _ => return None,
    };
    let word =
        0xa000_0000 | addressing | store << 21 | (len >> 2) << 15 | size << 13 | (p - 8) << 10 | d;
    if stride == 1 {
        Some((
            word | u32::from(nt),
            cpu::mnemonic_feats("pext"),
            "+sme2 or +sve2p1",
        ))
    } else {
        Some((
            word | 1 << 24 | u32::from(nt) << 3,
            extension("sme2"),
            "+sme2",
        ))
    }
}
