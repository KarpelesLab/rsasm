//! TI SLAZ158J (MSP430F2111 silicon errata), advisories CPU4 and
//! CPU11–CPU13, CPU19. See also SLAU208Q §§6.6.2.19–20 for the pipeline
//! rules when changing the interrupt enable bit.

use super::Isa;
use super::option::{INSERT_NOP, Issue, UNKNOWN_NOP, WARN_NOP};
use super::reg::{CG, PC, SP, SR};
use crate::arch::AsmCtx;
use crate::diag::DiagBag;
use crate::section::{SectionId, Variant};
use crate::source::Span;
use std::cell::RefCell;
use std::collections::BTreeMap;

const NOP: [u8; 2] = 0x4303u16.to_le_bytes();
const GIE: u16 = 0x08;
const CPUOFF: u16 = 0x10;

/// CPU4 is worked around by the immediate encoder even without a flag.
/// CPU8, CPU11 and CPU13 need a source change.
pub(super) fn check_operand(cx: &mut AsmCtx<'_>, span: Span, issue: Issue) {
    let features = cx.state.features;
    let message = match issue {
        Issue::Cpu4 => "CPU4 requires the long form of PUSH #4 or PUSH #8",
        Issue::Cpu8 => "CPU8 forbids an odd stack pointer value or offset",
        Issue::Cpu11 => "CPU11 forbids PC as the destination of a flag-changing instruction",
        Issue::Cpu13 => "CPU13 forbids SR as the destination of a flag-changing instruction",
        Issue::Cpu12 | Issue::Cpu19 => unreachable!("checked on the next instruction"),
    };
    if issue != Issue::Cpu4 && issue.fix(features) {
        cx.error(span, message);
    } else if issue.warn(features) {
        cx.diags.warning(span, message);
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Change {
    Enable,
    Disable,
    Unknown,
}

#[derive(Default, Copy, Clone)]
struct Effect {
    nop: bool,
    interrupt: Option<Change>,
    erratum: Option<Issue>,
}

/// Check the actual instruction to cover aliases such as DINT, EINT, CLR,
/// POP, ADC and RLA. An immediate is known only if the instruction has no
/// unresolved source field. In particular, `&8` reads memory at address 8.
fn inspect(cx: &mut AsmCtx<'_>, span: Span, isa: Isa, variant: &Variant) -> Effect {
    let mut effect = Effect::default();
    let words = variant.bytes.as_chunks::<2>().0;
    let first = u16::from_le_bytes(words[0]);
    if first == 0x4303 {
        effect.nop = true;
        return effect;
    }
    let index = usize::from(first & 0xf800 == 0x1800);
    let word = u16::from_le_bytes(words[index]);
    let dst = (word & 0xf) as u8;
    let op = word >> 12;
    // The address instructions and multiple rotates occupy their own
    // slots in format 0. Only MOVA, ADDA and SUBA can have an immediate.
    if op == 0 {
        let mode = (word >> 4) & 0xf;
        if dst == SP && matches!(mode, 8 | 10 | 11) && words.get(1).is_some_and(|w| w[0] & 1 != 0) {
            check_operand(cx, span, Issue::Cpu8);
        }
        if matches!(mode, 4 | 5 | 9..=11 | 13..=15) {
            if dst == PC {
                check_operand(cx, span, Issue::Cpu11);
            } else if dst == SR && !matches!(mode, 9 | 13) {
                check_operand(cx, span, Issue::Cpu13);
            }
        }
        return effect;
    }
    let double = op >= 4 && word & 0x80 == 0;
    // RRC, RRA and SXT with a register operand.
    let unary = matches!(word & 0xffb0, 0x1000 | 0x1100 | 0x1180);
    if !double && !unary {
        return effect;
    }

    let compares = matches!(op, 9 | 11); // CMP and BIT
    let changes_flags = unary || !matches!(op, 4 | 12 | 13); // except MOV, BIC, BIS
    if dst == PC && changes_flags {
        check_operand(cx, span, Issue::Cpu11);
        if compares {
            effect.erratum = Some(Issue::Cpu12);
        }
    }
    if !matches!(dst, SP | SR) {
        return effect;
    }
    if dst == SR && changes_flags && !compares {
        check_operand(cx, span, Issue::Cpu13);
    }
    if unary || compares {
        return effect;
    }

    let src = ((word >> 8) & 0xf) as u8;
    let mode = ((word >> 4) & 3) as u8;
    let constant = match (src, mode) {
        (CG, m) => Some([0, 1, 2, 0xffff][m as usize]),
        (SR, 2) => Some(4),
        (SR, 3) => Some(8),
        (PC, 3) if variant.fixups.is_empty() => {
            words.get(index + 1).copied().map(u16::from_le_bytes)
        }
        _ => None,
    };
    if dst == SP {
        // TI SLAZ218P CPU8. Besides the odd indexed offsets checked by
        // GNU as, catch an odd value written to an aligned stack pointer.
        if matches!(op, 4 | 5 | 8 | 13 | 14) && constant.is_some_and(|v| v & 1 != 0) {
            check_operand(cx, span, Issue::Cpu8);
        }
        return effect;
    }
    if matches!(op, 4 | 13 | 14) && constant.is_some_and(|v| v & CPUOFF != 0) {
        effect.erratum = Some(Issue::Cpu19);
    }
    effect.interrupt = match (op, constant) {
        // MOV, BIC, BIS, XOR and AND acting on GIE.
        (4, Some(v)) if v & GIE == 0 => Some(Change::Disable),
        (4, Some(_)) => Some(Change::Enable),
        (4, None) if src != SR || mode != 0 => Some(Change::Unknown),
        (12, Some(v)) if v & GIE != 0 => Some(Change::Disable),
        (13, Some(v)) if v & GIE != 0 => Some(Change::Enable),
        (14, Some(v)) if v & GIE != 0 => Some(Change::Unknown),
        (15, Some(v)) if v & GIE == 0 => Some(Change::Disable),
        _ => None,
    };
    if (effect.interrupt == Some(Change::Unknown) && cx.state.features & UNKNOWN_NOP == 0)
        || (effect.interrupt == Some(Change::Enable) && !isa.is_430x())
    {
        effect.interrupt = None;
    }
    effect
}

/// Each section has its own instruction stream. A .data switch cannot
/// satisfy a pending .text NOP or move that NOP into the data image.
#[derive(Default)]
pub(super) struct Tracker(RefCell<BTreeMap<SectionId, (Effect, Span)>>);

impl Tracker {
    pub(super) fn observe(
        &self,
        cx: &mut AsmCtx<'_>,
        span: Span,
        isa: Isa,
        variants: &mut [Variant],
    ) {
        let Some(variant) = variants.first().filter(|v| !v.bytes.is_empty()) else {
            return; // RPT is part of the following instruction.
        };
        let effect = inspect(cx, span, isa, variant);
        let mut pending = self.0.borrow_mut();
        let previous = pending
            .remove(&cx.section)
            .map(|(e, _)| e)
            .unwrap_or_default();
        if effect.nop || effect.interrupt.is_some() || effect.erratum.is_some() {
            pending.insert(cx.section, (effect, span));
        }
        if effect.nop {
            return;
        }
        let features = cx.state.features;
        let after = previous.after(features, cx.diags, span);
        let before = if isa.is_430x()
            && !previous.nop
            && previous.interrupt != Some(Change::Disable)
            && let Some(change @ (Change::Enable | Change::Unknown)) = effect.interrupt
        {
            check_interrupt(change, true, features, cx.diags, span)
        } else {
            false
        };
        let count = usize::from(after) + usize::from(before);
        if count != 0 {
            for variant in variants {
                let mut bytes = NOP.repeat(count);
                for fixup in &mut variant.fixups {
                    fixup.offset += bytes.len() as u32;
                }
                bytes.append(&mut variant.bytes);
                variant.bytes = bytes;
            }
        }
    }

    pub(super) fn finish(
        &self,
        features: u64,
        diags: &mut DiagBag,
    ) -> Vec<(SectionId, Span, Vec<u8>)> {
        std::mem::take(&mut *self.0.borrow_mut())
            .into_iter()
            .filter(|(_, (effect, span))| effect.after(features, diags, *span))
            .map(|(section, (_, span))| (section, span, NOP.to_vec()))
            .collect()
    }
}

impl Effect {
    /// A single NOP covers both an interrupt change and CPU19.
    fn after(self, features: u64, diags: &mut DiagBag, span: Span) -> bool {
        let mut insert = false;
        if let Some(issue) = self.erratum {
            if issue.warn(features) {
                let msg = if issue == Issue::Cpu12 {
                    "CPU12 requires a NOP after CMP or BIT with PC as the destination"
                } else {
                    "CPU19 requires a NOP after setting CPUOFF"
                };
                diags.warning(span, msg);
            }
            insert = issue.fix(features);
        }
        // An erratum can require the very same NOP. Avoid a second
        // missing-instruction warning if the workaround already covers it.
        if !insert && let Some(change) = self.interrupt {
            let covered = self.erratum.is_some_and(|issue| issue.warn(features));
            let flags = if covered {
                features & !WARN_NOP
            } else {
                features
            };
            insert = check_interrupt(change, false, flags, diags, span);
        }
        insert
    }
}

fn check_interrupt(
    change: Change,
    before: bool,
    features: u64,
    diags: &mut DiagBag,
    span: Span,
) -> bool {
    let insert = features & INSERT_NOP != 0;
    if features & WARN_NOP != 0 {
        let action = if insert {
            "NOP inserted"
        } else {
            "a NOP may be needed"
        };
        let place = if before { "before" } else { "after" };
        let event = match change {
            Change::Disable => "an interrupt disable instruction",
            Change::Enable => "an interrupt enable instruction",
            Change::Unknown => "a possible interrupt state change",
        };
        diags.warning(span, format!("{action} {place} {event}"));
    }
    insert
}
