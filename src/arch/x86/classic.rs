//! Optional 8086 through P6 instruction-set restrictions. The historical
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
const NAMES: &[&str] = &[
    "generic",
    "8086",
    "80186",
    "80286",
    "80386",
    "80486",
    "Pentium",
    "Pentium Pro",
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

/// Classify an already matched encoding. This distinguishes e.g. the
/// one-bit shift from the 186 immediate-count form and a 286 descriptor
/// instruction from the 486 INVLPG occupying another slot in the group.
pub(super) fn accepts(state: &ArchState, def: &Def, ops: &[Operand], prefixes: &[u8]) -> bool {
    let cpu = state.cpu_features[0];
    if cpu == 0 {
        return true;
    }
    if def.enc != Enc::Legacy || state.bits == 64 || def.pfx != 0 {
        return false;
    }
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
        // FSETPM appeared on the 287. The 387 added FSIN, FCOS,
        // FSINCOS, FPREM1 and the unordered compare operations.
        [0xdb, 0xe4] => I286,
        [0xd9, 0xf5 | 0xfb | 0xfe | 0xff] | [0xda, 0xe9] | [0xdd, 0xe0..=0xef] => I386,
        // FISTTP needs SSE3. FCMOV and FCOMI arrived with the P6.
        [0xdb | 0xdd | 0xdf] if def.modrm == ModRm::Ext(1) => return false,
        [0xda | 0xdb, 0xc0..=0xdf] | [0xdb | 0xdf, 0xe8..=0xf7] => I686,
        _ => I8086,
    };
    min <= cpu
}
