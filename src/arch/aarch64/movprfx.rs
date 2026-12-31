//! Arm DDI 0602, MOVPRFX (predicated and unpredicated). This is a
//! constraint on the instruction at PC+4, including intervening padding.
//! Record only fragments containing prefixes. Check them after relaxation
//! so that labels, section switches and zero-length padding are transparent.

use super::movprfx_data::consumers;
use crate::assembler::Assembler;
use crate::diag::Diagnostic;
use crate::section::{FragKind, Fragment};

pub(super) enum Predicate {
    Unpredicated,
    Sized,
    Half,
    Word,
    Double,
    Shift,
    Copy,
}

/// Fixed bits, opcode mask, governing predicate, a source in bits 9:5,
/// and the register mask of a source starting at bit 16. The last mask
/// excludes lane bits in indexed multiply and dot product encodings.
pub(super) struct Consumer(pub u32, pub u32, pub Predicate, pub bool, pub u32);

fn is_prefix(w: u32) -> bool {
    w & 0xffff_fc00 == 0x0420_bc00 || w & 0xff3e_e000 == 0x0410_2000
}

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
}

pub(super) fn contains_prefix(bytes: &[u8]) -> bool {
    words(bytes).any(is_prefix)
}

fn violation(prefix: u32, next: u32) -> Option<&'static str> {
    let Some(Consumer(_, _, pred, low, high)) =
        consumers(next >> 24).iter().find(|c| next & c.1 == c.0)
    else {
        return Some("expected a compatible destructive or merging SVE instruction");
    };
    let zd = prefix & 31;
    if next & 31 != zd {
        return Some("the destination vector differs from the prefix");
    }
    if (*low && (next >> 5) & 31 == zd) || (*high != 0 && (next >> 16) & high == zd) {
        return Some("another source overlaps the prefix destination");
    }
    if prefix & 0xff3e_e000 == 0x0410_2000 {
        use Predicate::*;
        let pg = match pred {
            Unpredicated => return Some("this instruction requires an unpredicated prefix"),
            Copy => next >> 16 & 15,
            _ => next >> 10 & 7,
        };
        if pg != prefix >> 10 & 7 {
            return Some("the governing predicate differs from the prefix");
        }
        // Use the widest converted element, ignoring the fixed 64-bit
        // right operand of a wide shift. Immediate shifts encode the
        // element size in the highest set bit of tszh:tszl.
        let size = match pred {
            Half => 1,
            Word => 2,
            Double => 3,
            Shift => ((next >> 20 & 12) | (next >> 8 & 3)).checked_ilog2()?,
            _ => next >> 22 & 3,
        };
        if size != prefix >> 22 & 3 {
            return Some("the element size differs from the prefix");
        }
    }
    None
}

fn bytes(frag: &Fragment) -> &[u8] {
    match &frag.kind {
        FragKind::Bytes { variants, chosen } => &variants[*chosen].bytes,
        _ => &[],
    }
}

impl Assembler {
    pub(crate) fn check_movprfx(&mut self) {
        for &(sid, index) in &self.movprfx {
            let frags = &self.sections[sid.0 as usize].frags[index as usize..];
            let span = frags[0].span;
            let mut insns = words(bytes(&frags[0])).peekable();
            while let Some(prefix) = insns.next() {
                if !is_prefix(prefix) {
                    continue;
                }
                let (next, at) = if let Some(&w) = insns.peek() {
                    (Some(w), span)
                } else if let Some(frag) = frags[1..].iter().find(|f| f.size() != 0) {
                    (words(bytes(frag)).next(), frag.span)
                } else {
                    (None, span)
                };
                let reason = match next {
                    Some(w) => violation(prefix, w),
                    None => Some("missing an instruction immediately after the prefix"),
                };
                if let Some(reason) = reason {
                    let mut diag = Diagnostic::warning(
                        at,
                        format!("unpredictable `movprfx` sequence: {reason}"),
                    );
                    if at != span {
                        diag = diag.with_note(span, "prefix is here");
                    }
                    self.diags.emit(diag);
                }
            }
        }
    }
}
