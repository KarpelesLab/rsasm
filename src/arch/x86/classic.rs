//! Optional classic and GNU generic instruction-set restrictions. The historical
//! i8086 and i386 targets name code modes, so a user may still place 386
//! instructions in 16-bit code. Numbered 80xxx profiles and --mcpu opt
//! into processor checks. Level zero means unrestricted.
use super::insn::{Def, Enc, ModRm, Op};
use super::operand::Operand;
use super::reg::RegClass;
use crate::arch::ArchState;

pub(super) const I8086: u64 = 1;
pub(super) const I186: u64 = 2;
pub(super) const I286: u64 = 3;
pub(super) const I386: u64 = 4;
pub(super) const I486: u64 = 5;
pub(super) const I586: u64 = 6;
pub(super) const I686: u64 = 7;
pub(super) const GENERIC32: u64 = 8;
pub(super) const GENERIC64: u64 = 9;
// cpu_features[1] overrides the profile's choice of multi-byte NOPs.
pub(super) const NOP_ON: u64 = 1;
pub(super) const NOP_OFF: u64 = 2;
const NAMES: &[&str] = &[
    "generic",
    "8086",
    "80186",
    "80286",
    "80386",
    "80486",
    "Pentium",
    "Pentium Pro",
    "generic32",
    "generic64",
];

pub(super) fn model(name: &str) -> Option<u64> {
    Some(match name.strip_prefix('i').unwrap_or(name) {
        "8086" | "8088" => I8086,
        "186" | "80186" | "188" | "80188" => I186,
        "286" | "80286" => I286,
        "386" | "80386" => I386,
        "486" | "80486" => I486,
        "586" | "pentium" => I586,
        "686" | "pentiumpro" => I686,
        _ => return None,
    })
}

pub(super) fn pre_386(state: &ArchState) -> bool {
    (I8086..I386).contains(&state.cpu_features[0])
}

pub(super) fn name(state: &ArchState) -> &'static str {
    NAMES
        .get(state.cpu_features[0] as usize)
        .copied()
        .unwrap_or("generic")
}

/// GNU's generic64 baseline extends the P6 with SYSCALL, long mode,
/// CLFLUSH, MMX and SSE2. Match entire opcode maps and mandatory prefixes:
/// e.g. MOVLPS shares 0F 12 with later SSE3 duplicate instructions.
fn generic64_extra(def: &Def) -> bool {
    match def.opcode.as_slice() {
        [0x0f, 0x05 | 0x07] | [0x0f, 0x01, 0xf8] => true,
        [0x0f, 0x18] => matches!(def.modrm, ModRm::Ext(0..=3)),
        [0x0f, 0xae] => def.pfx == 0 && matches!(def.modrm, ModRm::Ext(0..=3 | 7)),
        [0x0f, 0xae, 0xe8 | 0xf0 | 0xf8] => true,
        [0x0f, 0x12 | 0x16 | 0x2b] => matches!(def.pfx, 0 | 0x66),
        [
            0x0f,
            0x10..=0x17
            | 0x28..=0x2f
            | 0x50..=0x77
            | 0x7e..=0x7f
            | 0xc2..=0xc6
            | 0xd1..=0xef
            | 0xf1..=0xfe,
        ] => true,
        _ => false,
    }
}

/// Classify an already matched encoding. This distinguishes e.g. the
/// one-bit shift from the 186 immediate-count form and a 286 descriptor
/// instruction from the 486 INVLPG occupying another slot in the group.
pub(super) fn accepts(state: &ArchState, def: &Def, ops: &[Operand], prefixes: &[u8]) -> bool {
    let cpu = state.cpu_features[0];
    if state.cpu_features[1] == NOP_OFF && def.opcode == [0x0f, 0x1f] {
        return false;
    }
    if cpu == 0 {
        return true;
    }
    if def.enc != Enc::Legacy || prefixes.contains(&0xd5) || state.bits == 64 && cpu != GENERIC64 {
        return false;
    }
    if state.cpu_features[1] == NOP_ON && def.opcode == [0x0f, 0x1f] {
        return true;
    }
    if matches!(cpu, GENERIC32 | GENERIC64)
        && matches!(
            def.opcode.as_slice(),
            [0xf3, 0x90] | [0x0f, 0x0b | 0xaa | 0xb9 | 0xff]
        )
    {
        return true;
    }
    if cpu == GENERIC64 {
        // LAHF/SAHF in long mode and CMPXCHG16B are separate extensions.
        if state.bits == 64 && matches!(def.opcode.as_slice(), [0x9e | 0x9f])
            || def.opcode == [0x0f, 0xc7] && def.opsize == 64
        {
            return false;
        }
        if generic64_extra(def) {
            return true;
        }
    }
    if def.pfx != 0 {
        return false;
    }
    // The generic32 baseline is an i386 without the optional 387.
    let cpu = if cpu == GENERIC32 {
        if matches!(
            def.opcode.as_slice(),
            [0xd8..=0xdf, ..] | [0x9b, 0xd8..=0xdf, ..]
        ) {
            return false;
        }
        I386
    } else {
        cpu
    };
    if pre_386(state)
        && (state.bits != 16
            || def.opsize == 32
            || prefixes.iter().any(|b| matches!(b, 0x64..=0x67))
            || ops
                .iter()
                .filter_map(Operand::reg)
                .any(|r| r.class == RegClass::Segment && r.num >= 4))
    {
        return false;
    }
    let min = match def.opcode.as_slice() {
        // Conditional near branches are synthesized before the 386.
        [0x0f, 0x80..=0x8f] if matches!(def.ops.as_slice(), [Op::Rel(_)]) => I8086,
        [0x0f, 0x01] if def.modrm == ModRm::Ext(7) => I486,
        [0x0f, 0x00] if def.pfx == 0xf2 => return false, // LKGS
        [0x0f, 0x00..=0x03 | 0x06] => I286,
        // Intel 80386 PRM fig. 10-4 and i486 PRM figs. 10-4 and 10-6.
        // Both have TLB registers TR6/TR7. The 486 adds TR3..TR5
        // for the on-chip cache. Other ModRM.reg values are reserved.
        [0x0f, 0x24 | 0x26] => {
            return ops.iter().filter_map(Operand::reg).any(|r| {
                r.class == RegClass::Test && matches!((cpu, r.num), (I386, 6..=7) | (I486, 3..=7))
            });
        }
        [
            0x0f,
            0x20..=0x23
            | 0x90..=0x9f
            | 0xa0..=0xa1
            | 0xa3..=0xa5
            | 0xa8..=0xa9
            | 0xab..=0xad
            | 0xaf
            | 0xb2..=0xb7
            | 0xba..=0xbf,
        ] => I386,
        [
            0x0f,
            0x08 | 0x09 | 0xa2 | 0xaa | 0xb0 | 0xb1 | 0xc0 | 0xc1 | 0xc8..=0xcf,
        ] => I486,
        [0x0f, 0x30..=0x32] => I586,
        [0x0f, 0xc7] if def.modrm == ModRm::Ext(1) => I586,
        [0x0f, 0x0b | 0x1f | 0x33..=0x35 | 0x40..=0x4f] => I686,
        [0x0f | 0xf2 | 0xf3, ..] | [0xc6 | 0xc7, 0xf8] => return false,
        [0x60..=0x62 | 0x68..=0x6f | 0xc0..=0xc1 | 0xc8..=0xc9] => I186,
        [0x63] => I286,
        [0xf1] => I386,
        // FSETPM and FRSTPM appeared on the 287. The 387 added FSIN, FCOS,
        // FSINCOS, FPREM1 and the unordered compare operations.
        [0xdb, 0xe4 | 0xe5] => I286,
        [0xd9, 0xf5 | 0xfb | 0xfe | 0xff] | [0xda, 0xe9] | [0xdd, 0xe0..=0xef] => I386,
        // FISTTP needs SSE3. FCMOV and FCOMI arrived with the P6.
        [0xdb | 0xdd | 0xdf] if def.modrm == ModRm::Ext(1) => return false,
        [0xda | 0xdb, 0xc0..=0xdf] | [0xdb | 0xdf, 0xe8..=0xf7] => I686,
        _ => I8086,
    };
    min <= cpu
}
