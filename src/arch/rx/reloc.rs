//! ELF relocation types for RX (`R_RX_*`).
//!
//! The numbers are the ones `rx-elf-readelf -r` printed for objects GNU as
//! 2.47 produced, cross-checked against binutils' `include/elf/rx.h`.
//!
//! RX's psABI spells its absolute data relocations as *signed* (`DIR8S`,
//! `DIR16S`, `DIR24S`), and those are what GNU as emits for `.byte`, `.short`
//! and `.3byte`. A 16-bit immediate inside an instruction is the unsigned-
//! agnostic `DIR16` instead, and `int #n` is the unsigned `DIR8U`.

pub const DIR32: u32 = 0x01;
pub const DIR24S: u32 = 0x02;
pub const DIR16: u32 = 0x03;
pub const DIR16U: u32 = 0x04;
pub const DIR16S: u32 = 0x05;
pub const DIR8U: u32 = 0x07;
pub const DIR8S: u32 = 0x08;
pub const DIR24S_PCREL: u32 = 0x09;
pub const DIR16S_PCREL: u32 = 0x0a;
pub const DIR8S_PCREL: u32 = 0x0b;
/// Push a symbol plus addend, then write a scaled displacement.
const SYM: u32 = 0x80;
pub const OPNEG: u32 = 0x81;
const OPSUB: u32 = 0x83;
pub const ABS16UL: u32 = 0x4c;
pub const ABS16UW: u32 = 0x4d;
pub const ABS8UL: u32 = 0x4e;
pub const ABS8UW: u32 = 0x4f;
/// Data stored in the opposite byte order from the ELF target.
pub const DIR32_REV: u32 = 0x10;
pub const DIR16_REV: u32 = 0x11;
/// The 3-bit displacement of `bra.s`, `beq.s` and `bne.s`.
///
/// Unlike the other PC-relative types, the linker does not add one to it:
/// the field lives in the opcode byte itself, so the displacement really is
/// measured from the relocated address.
pub const DIR3U_PCREL: u32 = 0x12;

/// The relocation for an `n`-byte data reference.
///
/// RX has no direct PC-relative data relocation. A difference like
/// `.long sym - .` uses [`stack`] instead.
pub fn data(size: u8, pcrel: bool) -> Option<u32> {
    if pcrel {
        return None;
    }
    Some(match size {
        1 => DIR8S,
        2 => DIR16S,
        3 => DIR24S,
        4 => DIR32,
        _ => return None,
    })
}

/// Emit the operation sequence used by rx-elf-as for a deferred
/// difference, negated immediate or scaled displacement. The final
/// ABS operations correspond to direct relocations plus 0x40.
pub fn stack(
    kind: &crate::section::FixupKind,
    difference: bool,
) -> Option<crate::arch::StackRelocs> {
    let write = match kind.reloc {
        OPNEG => match kind.size {
            1 => 0x48, // ABS8S
            2 => 0x45, // ABS16S
            3 => 0x42, // ABS24S
            4 => 0x41, // ABS32
            _ => return None,
        },
        ABS8UL | ABS8UW | ABS16UL | ABS16UW => kind.reloc,
        DIR32 | DIR24S | DIR16 | DIR16U | DIR8U | DIR16_REV | DIR32_REV if difference => {
            kind.reloc + 0x40
        }
        DIR8S | DIR16S if difference => match (kind.size, kind.signed) {
            (1, false) => 0x46, // ABS8
            (2, false) => 0x43, // ABS16
            _ => kind.reloc + 0x40,
        },
        _ => return None,
    };
    let mut operations = Vec::with_capacity(3);
    if difference {
        operations.push((OPSUB, 0));
    }
    if kind.reloc == OPNEG {
        operations.push((OPNEG, 0));
    }
    operations.push((write, 0));
    Some(crate::arch::StackRelocs {
        symbol: SYM,
        operations,
    })
}
