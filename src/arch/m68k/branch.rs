//! `Bcc`, `BRA`, `BSR` and `DBcc`.
//!
//! A branch is `0110 cccc dddddddd`: the low byte of the opcode word is an
//! 8-bit displacement from the address of the next word. Two of its values are
//! not displacements at all but escape codes:
//!
//! - `$00` means a 16-bit displacement follows. So a short branch to the very
//!   next instruction cannot exist — its displacement would be 0 — and GNU as
//!   assembles `bra next` as `6000 0002`.
//! - `$FF` means, on the 68020 and later, that a 32-bit displacement follows.
//!   A short displacement of -1 would land on an odd address anyway.
//!
//! A single PC8 fixup excludes the escape codes both while relaxing and
//! when checking the selected form. An explicitly short branch to an
//! unresolved target uses the normal PC8 relocation.
//!
//! Which forms an unsized branch may take depends on the syntax. Motorola
//! assemblers relax `bra` to whatever reaches. GNU as does that only for its
//! `jbsr`/`jra`/`jbCC` pseudo-ops and keeps a plain `bra` at 16 bits
//! (checked: `bra` to a label two bytes back is `6000 fffc` there, but
//! `60fc` under `--mri`).

use super::Cpu;
use super::reloc;
use crate::expr::ExprRef;
use crate::section::{Fixup, FixupKind, Variant};
use crate::source::Span;

/// The size a branch was written with.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum BranchSize {
    /// `.s` or `.b`.
    Short,
    Word,
    /// `.l`: 32-bit, 68020 and later.
    Long,
    /// No size: relax to whatever reaches.
    Relax,
}

fn fixup(offset: u32, expr: ExprRef, kind: FixupKind, span: Span) -> Fixup {
    Fixup {
        offset,
        expr,
        kind,
        span,
    }
}

fn short(op: u8, cpu: Cpu, target: ExprRef, span: Span) -> Variant {
    // The displacement is measured from the end of the opcode word,
    // one byte past the field.
    let pc = FixupKind::pcrel(1, 1).with_reloc(reloc::R_68K_PC8);
    let kind = if cpu.name == super::apollo::MODEL.name {
        // AC68080 PRM pp. 15-17. An odd byte encodes an even offset
        // outside the normal range. $ff still means a long displacement.
        pc.with_field(9, 2)
            .accepting(|n| !matches!(n, -130 | 0))
            .with_range_hint("a 68080 short branch cannot encode -130 or 0")
            .scatter(|_, n| {
                (if (-128..=126).contains(&n) {
                    n
                } else {
                    n ^ 0x81
                }) as u64
            })
    } else {
        pc.accepting(|n| !matches!(n, -1 | 0))
            .with_range_hint("a short branch cannot encode displacements of -1 or 0")
    };
    Variant {
        bytes: vec![op, 0],
        fixups: vec![fixup(1, target, kind, span)],
    }
}

fn word(op: u8, target: ExprRef, span: Span) -> Variant {
    Variant {
        bytes: vec![op, 0, 0, 0],
        fixups: vec![fixup(
            2,
            target,
            FixupKind::pcrel(2, 0).with_reloc(reloc::R_68K_PC16),
            span,
        )],
    }
}

fn long(op: u8, target: ExprRef, span: Span) -> Variant {
    Variant {
        bytes: vec![op, 0xff, 0, 0, 0, 0],
        fixups: vec![fixup(
            2,
            target,
            FixupKind::pcrel(4, 0).with_reloc(reloc::R_68K_PC32),
            span,
        )],
    }
}

/// What a 68000 does when 16 bits do not reach: an absolute `jmp` or `jsr`,
/// behind a short branch on the opposite condition for `Bcc`. This is the
/// sequence GNU as `-m68000` emits.
fn far(cond: u8, target: ExprRef, span: Span) -> Variant {
    let abs = FixupKind::data(4).with_reloc(reloc::R_68K_32);
    match cond {
        0 | 1 => Variant {
            bytes: vec![0x4e, if cond == 0 { 0xf9 } else { 0xb9 }, 0, 0, 0, 0],
            fixups: vec![fixup(2, target, abs, span)],
        },
        _ => Variant {
            bytes: vec![0x60 | (cond ^ 1), 0x06, 0x4e, 0xf9, 0, 0, 0, 0],
            fixups: vec![fixup(4, target, abs, span)],
        },
    }
}

/// `Bcc`, `BRA` (`cond` 0) or `BSR` (`cond` 1). `constant` says the target
/// is a number rather than a label.
pub(crate) fn bcc(
    cond: u8,
    size: BranchSize,
    cpu: Cpu,
    target: ExprRef,
    constant: bool,
    span: Span,
) -> Vec<Variant> {
    let op = 0x60 | cond;
    match size {
        // A number is no distance relaxation can settle, and GNU as jumps to
        // it absolutely: `jra 0x100` is `jmp 0x100`.
        BranchSize::Relax if constant => vec![far(cond, target, span)],
        BranchSize::Short => vec![short(op, cpu, target, span)],
        BranchSize::Word => vec![word(op, target, span)],
        BranchSize::Long => vec![long(op, target, span)],
        BranchSize::Relax => {
            let mut v = vec![short(op, cpu, target, span)];
            v.push(word(op, target, span));
            v.push(if cpu.long_branch_for(cond) {
                long(op, target, span)
            } else {
                far(cond, target, span)
            });
            v
        }
    }
}

// The 68080's DBcc.L and FDBcc.L set the low displacement bit to
// request a long counter. Biasing the PC by -1 puts the selector into
// the addend of a PC16 relocation as well as into a resolved field.
pub(super) fn counter_kind(long: bool) -> FixupKind {
    let pc = FixupKind::pcrel(2, -i8::from(long)).with_reloc(reloc::R_68K_PC16);
    if long {
        pc.accepting(|n| n & 1 != 0)
            .with_range_hint("a 68080 loop target must be word aligned")
    } else {
        pc.with_field(16, 2)
    }
}

/// `DBcc`: a 16-bit displacement, measured from the displacement word.
///
/// A label out of that reach, or in another section, gets what GNU as
/// emulates it with: the `DBcc` skips over a short branch around a long one,
///
/// ```text
///     dbcc  dn,1f       ; 5xc8 0004
///     bra.s 2f          ; 6006
/// 1:  bra.l target      ; 60ff xxxx xxxx, or jmp target (4ef9) on a 68000
/// 2:
/// ```
///
/// A number is the displacement's word alone, since no relaxation can place
/// it. GNU as writes that word as zero and emits no relocation for it at all,
/// leaving a branch to the next word; rsasm relocates it.
pub(crate) fn dbcc(
    cond: u8,
    reg: u8,
    cpu: Cpu,
    long_counter: bool,
    target: ExprRef,
    constant: bool,
    span: Span,
) -> Vec<Variant> {
    let w = 0x50c8 | (cond as u16) << 8 | reg as u16;
    let mut v = word(0, target, span);
    let apollo = cpu.name == super::apollo::MODEL.name;
    if apollo {
        v.fixups[0].kind = counter_kind(long_counter);
    }
    v.bytes[..2].copy_from_slice(&w.to_be_bytes());
    if constant {
        return vec![v];
    }
    let mut bytes = w.to_be_bytes().to_vec();
    bytes.extend_from_slice(&[0x00, 0x04 | u8::from(long_counter), 0x60, 0x06]);
    let kind = if cpu.long_branch() {
        bytes.extend_from_slice(&[0x60, 0xff]);
        FixupKind::pcrel(4, 0).with_reloc(reloc::R_68K_PC32)
    } else {
        bytes.extend_from_slice(&[0x4e, 0xf9]);
        FixupKind::data(4).with_reloc(reloc::R_68K_32)
    };
    let kind = if apollo { kind.with_field(32, 2) } else { kind };
    bytes.extend_from_slice(&[0; 4]);
    let long = Variant {
        bytes,
        fixups: vec![fixup(8, target, kind, span)],
    };
    vec![v, long]
}
