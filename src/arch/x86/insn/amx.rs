//! Intel Advanced Matrix Extensions. See Intel ISA Extensions Reference
//! 319433-059 ch. 3, and revision 057 for the withdrawn TRANSPOSE forms.
//! Tile arithmetic always uses VEX with L=W=0. The APX module promotes
//! tile memory operations to extended EVEX for access to r16–r31.

use super::{Def, ModRm, NOMASK, ONLY64, Op, SIBMEM, Tbl, Tuple, Vk, add, d};

/// (mnemonic, pp, map, opcode, number of destination tiles)
pub(super) const LOADS: &[(&str, u8, u8, u8, u8)] = &[
    ("tileloadd", 0xf2, 2, 0x4b, 1),
    ("tileloaddt1", 0x66, 2, 0x4b, 1),
    ("tileloaddrs", 0xf2, 2, 0x4a, 1),
    ("tileloaddrst1", 0x66, 2, 0x4a, 1),
    ("t2rpntlvwz0", 0x00, 2, 0x6e, 2),
    ("t2rpntlvwz0t1", 0x00, 2, 0x6f, 2),
    ("t2rpntlvwz1", 0x66, 2, 0x6e, 2),
    ("t2rpntlvwz1t1", 0x66, 2, 0x6f, 2),
    ("t2rpntlvwz0rs", 0x00, 5, 0xf8, 2),
    ("t2rpntlvwz0rst1", 0x00, 5, 0xf9, 2),
    ("t2rpntlvwz1rs", 0x66, 5, 0xf8, 2),
    ("t2rpntlvwz1rst1", 0x66, 5, 0xf9, 2),
];

fn amx(ops: Vec<Op>, pfx: u8, op: u8, modrm: ModRm) -> Def {
    d(ops, &[op], modrm, 0)
        .pfx(pfx)
        .map(2)
        .vex(128)
        .flags(ONLY64)
}

/// The row selector is the third operand. A GPR selector occupies EVEX.vvvv
/// in map 2. An immediate moves the opcode to map 3 and uses a trailing byte.
fn install_rows(t: &mut Tbl) {
    for (name, reg_pp, reg_op, imm_pp, imm_op) in [
        ("tcvtrowd2ps", 0xf3, 0x4a, 0xf3, 0x07),
        ("tcvtrowps2bf16h", 0xf2, 0x6d, 0xf2, 0x07),
        ("tcvtrowps2bf16l", 0xf3, 0x6d, 0xf3, 0x77),
        ("tcvtrowps2phh", 0x00, 0x6d, 0x00, 0x07),
        ("tcvtrowps2phl", 0x66, 0x6d, 0xf2, 0x77),
        ("tilemovrow", 0x66, 0x4a, 0x66, 0x07),
    ] {
        let row = |selector, pp, map, op| {
            let ops = vec![Op::V(Vk::Zmm), Op::Vr(Vk::Tmm), selector];
            d(ops, &[op], ModRm::Reg, 0)
                .map(map)
                .pfx(pp)
                .evex(512, Tuple::None)
                .flags(ONLY64 | NOMASK)
        };
        add(
            t,
            name,
            vec![
                row(Op::NdsR(4), reg_pp, 2, reg_op),
                row(Op::UImm(1), imm_pp, 3, imm_op),
            ],
        );
    }
}

pub fn install(t: &mut Tbl) {
    let tmm = Vk::Tmm;
    for (mnem, pfx) in [("ldtilecfg", 0x00u8), ("sttilecfg", 0x66)] {
        add(
            t,
            mnem,
            vec![amx(vec![Op::UnsizedMem], pfx, 0x49, ModRm::Ext(0))],
        );
    }
    // `tilerelease` has a fixed ModRM byte, and `tilezero` a register in
    // ModRM.reg with nothing in r/m; the suffix byte and a register-only
    // ModRM say both.
    add(
        t,
        "tilerelease",
        vec![amx(vec![], 0x00, 0x49, ModRm::None).suffix(0xc0)],
    );
    add(
        t,
        "tilezero",
        vec![amx(vec![Op::V(tmm)], 0xf2, 0x49, ModRm::Reg)],
    );
    for &(name, pp, map, opcode, count) in LOADS {
        let mut row = amx(vec![Op::V(tmm), Op::UnsizedMem], pp, opcode, ModRm::Reg)
            .map(map)
            .flags(SIBMEM);
        if count > 1 {
            row = row.group(0, count);
        }
        add(t, name, vec![row]);
    }
    add(
        t,
        "tilestored",
        vec![amx(vec![Op::UnsizedMem, Op::V(tmm)], 0xf3, 0x4b, ModRm::Reg).flags(SIBMEM)],
    );
    for (name, pp, op) in [("ttransposed", 0xf3, 0x5f), ("tconjtfp16", 0x66, 0x6b)] {
        add(
            t,
            name,
            vec![amx(vec![Op::V(tmm), Op::Vr(tmm)], pp, op, ModRm::Reg)],
        );
    }
    // Tile arithmetic: `op dst, src1, src2`, with `src2` in `vvvv`.
    for (mnem, pfx, op) in [
        ("tdpbssd", 0xf2u8, 0x5eu8),
        ("tdpbsud", 0xf3, 0x5e),
        ("tdpbusd", 0x66, 0x5e),
        ("tdpbuud", 0x00, 0x5e),
        ("tdpbf16ps", 0xf3, 0x5c),
        ("tdpfp16ps", 0xf2, 0x5c),
        ("tcmmimfp16ps", 0x66, 0x6c),
        ("tcmmrlfp16ps", 0x00, 0x6c),
        ("tconjtcmmimfp16ps", 0x00, 0x6b),
        ("ttcmmimfp16ps", 0xf2, 0x6b),
        ("ttcmmrlfp16ps", 0xf3, 0x6b),
        ("ttdpbf16ps", 0xf3, 0x6c),
        ("ttdpfp16ps", 0xf2, 0x6c),
        ("tmmultf32ps", 0x66, 0x48),
        ("ttmmultf32ps", 0x00, 0x48),
    ] {
        add(
            t,
            mnem,
            vec![amx(
                vec![Op::V(tmm), Op::V(tmm), Op::Nds(tmm)],
                pfx,
                op,
                ModRm::Reg,
            )],
        );
    }
    for (name, pp) in [
        ("tdpbf8ps", 0x00),
        ("tdpbhf8ps", 0xf2),
        ("tdphbf8ps", 0xf3),
        ("tdphf8ps", 0x66),
    ] {
        let ops = vec![Op::V(tmm), Op::Vr(tmm), Op::Nds(tmm)];
        add(t, name, vec![amx(ops, pp, 0xfd, ModRm::Reg).map(5)]);
    }
    install_rows(t);
}
