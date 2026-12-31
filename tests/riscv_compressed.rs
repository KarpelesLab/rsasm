//! Explicit compressed instructions checked with GNU as 2.47 and LLVM 22.
#![cfg(feature = "riscv")]

mod common;
use common::*;

#[test]
fn explicit_compressed_register_and_immediate_fields() {
    for (isa, source, expected) in [
        (
            "rv64gc",
            "c.unimp
         c.ebreak
         c.nop
         c.nop -1
         c.li a0,31
         c.addi a0,-32
         c.addiw a1,0
         c.slli a0,63
         c.srai a0,32
         c.srli a1,0
         c.andi a2,-7",
            "00 00 02 90 01 00 7d 10 7d 45 01 15 81 25 7e 15 01 95 81 81 65 9a",
        ),
        (
            "rv64gc",
            "c.addi4spn a0,sp,1020
         c.addi16sp sp,-512
         c.addi16sp sp,496
         c.lui a0,0xfffff
         c.mv a1,a0
         c.add a1,a0
         c.addw a1,a0
         c.subw a1,a0
         c.or a1,a0
         c.xor a1,a0
         c.and a1,a0
         c.sub a1,a0
         c.jr ra
         c.jalr t1",
            "e8 1f 01 71 7d 61 7d 75 aa 85 aa 95 a9 9d 89 9d c9 8d a9 8d e9 8d 89 8d 82 80 02 93",
        ),
        (
            "rv64gc",
            "c.lw a0,124(a1)
         c.sw a0,124(a1)
         c.ld a0,248(a1)
         c.sd a0,248(a1)
         c.ldsp t6,504(sp)
         c.sdsp zero,0(sp)
         c.lwsp t1,252(sp)
         c.swsp t6,252(sp)
         c.fldsp f0,8(sp)
         c.fsd fa0,248(a1)",
            "e8 5d e8 dd e8 7d e8 fd fe 7f 02 e0 7e 53 fe df 22 20 e8 bd",
        ),
        (
            "rv32gc",
            "c.flw fa0,124(a1)
         c.fsw fa0,124(a1)
         c.flwsp f0,252(sp)
         c.fswsp f31,252(sp)
         c.fld fa0,248(a1)
         c.fsdsp f31,504(sp)",
            "e8 7d e8 fd 7e 70 fe ff e8 3d fe bf",
        ),
        (
            "rv64ib_zcb_zmmul_zihintntl_zcmop",
            "c.lbu a0,3(a1)
         c.lh a0,2(a1)
         c.lhu a0,2(a1)
         c.sb a0,3(a1)
         c.sh a0,2(a1)
         c.mul a0,a1
         c.not a0
         c.sext.b a0
         c.sext.h a0
         c.zext.b a0
         c.zext.h a0
         c.zext.w a0
         c.ntl.pall
         c.mop.15",
            "e8 81 e8 85 a8 85 e8 89 a8 8d 4d 9d 75 9d 65 9d 6d 9d 61 9d 69 9d 71 9d 0e 90 81 67",
        ),
        (
            "rv32i_zclsd",
            "ld a0,8(sp)
         sd a0,8(sp)
         c.ld a0,8(a1)
         c.sd a0,8(a1)
         c.ldsp a0,8(sp)
         c.sdsp a0,8(sp)",
            "22 65 2a e4 88 65 88 e5 22 65 2a e4",
        ),
        (
            "rv64i_zcmp_zcmt",
            "cm.push {ra,s0-s11},-160
         cm.mva01s s0,s7
         cm.mvsa01 s7,s0
         cm.popretz {x1,x8-x9,x18-x27},160
         cm.jt 31
         cm.jalt 32
         cm.jalt 255",
            "fe b8 7e ac a2 af fe bc 7e a0 82 a0 fe a3",
        ),
        (
            "rv32i_zcmp_zcmt",
            "cm.push {ra,s0-s2},-16
         cm.pop {ra,s0-s2},16
         cm.push {ra},-64
         cm.popret {ra},64",
            "72 b8 72 ba 4e b8 4e be",
        ),
    ] {
        let target = if isa.starts_with("rv32") {
            "riscv32"
        } else {
            "riscv64"
        };
        let src = format!(".option arch, {isa}\n{source}");
        assert_eq!(hex(&text_for(target, &src)), expected, "{isa}");
    }
}

#[test]
fn zcb_compresses_the_corresponding_wide_instructions() {
    let arch = ".option arch, rv64ib_zcb_zmmul\n";
    let regular = "lbu a0,3(a1)
        lh a0,2(a1)
        lhu a0,2(a1)
        sb a0,3(a1)
        sh a0,2(a1)
        mul a0,a0,a1
        not a0,a0
        sext.b a0,a0
        sext.h a0,a0
        zext.b a0,a0
        zext.h a0,a0
        zext.w a0,a0";
    let compressed = "c.lbu a0,3(a1)
        c.lh a0,2(a1)
        c.lhu a0,2(a1)
        c.sb a0,3(a1)
        c.sh a0,2(a1)
        c.mul a0,a1
        c.not a0
        c.sext.b a0
        c.sext.h a0
        c.zext.b a0
        c.zext.h a0
        c.zext.w a0";
    assert_eq!(
        text_for("riscv64", &format!("{arch}{regular}")),
        text_for("riscv64", &format!("{arch}{compressed}"))
    );
    let src = format!("{arch}.option norvc\n{regular}");
    assert_eq!(text_for("riscv64", &src).len(), 48);
}

#[test]
fn compressed_branches_use_the_same_relaxation_candidates() {
    let local = ".option norelax\n1: c.nop\nc.beqz a0,1b\nc.bnez a1,1b\nc.j 1b";
    assert_eq!(hex(&text_for("riscv64", local)), "01 00 7d dd f5 fd ed bf");
    assert_eq!(
        hex(&text_for("riscv32", ".option norelax\n1: c.nop\nc.jal 1b")),
        "01 00 fd 3f"
    );
    let src = "c.j external\nc.beqz a0,external";
    assert_eq!(
        hex(&text_for("riscv64", src)),
        "6f 00 00 00 19 e1 6f 00 00 00"
    );
    let asm = assemble_for("riscv64", src);
    assert_eq!(
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.kind))
            .collect::<Vec<_>>(),
        [(0, 17), (6, 17)]
    );
    let src = "c.beqz a0,target\n.space 256\ntarget:";
    assert_eq!(text_for("riscv64", src).len(), 260);
}

#[test]
fn hints_and_optional_subsets_are_selected_explicitly() {
    assert_eq!(
        hex(&text_for(
            "riscv64",
            "c.li zero,7\nc.add zero,a0\nc.slli zero,0"
        )),
        "1d 40 2a 90 02 00"
    );
    let hints = ".option arch, +zihintntl\nntl.p1\nc.ntl.p1\nadd zero,zero,x2";
    assert_eq!(hex(&text_for("riscv64", hints)), "0a 90 0a 90 33 00 20 00");
    let shadow = ".option arch, rv64i_zcmop_zicfiss\nc.sspush ra\nc.sspopchk t0";
    assert_eq!(hex(&text_for("riscv64", shadow)), "81 60 81 62");
    let src = ".option arch, rv32e_zcmp\ncm.push {ra,s0-s1},-16\ncm.pop {x1,x8-x9},16";
    assert_eq!(hex(&text_for("riscv32", src)), "62 b8 62 ba");
}

#[test]
fn compressed_mnemonics_reject_invalid_forms_instead_of_widening() {
    for (isa, source) in [
        ("rv64i", "c.nop"),
        ("rv64gc", "c.jal ."),
        ("rv32gc", "c.addiw a0,1"),
        ("rv64gc", "c.nop 0"),
        ("rv64gc", "c.addi a0,-33"),
        ("rv64gc", "c.addi a0,32"),
        ("rv64gc", "c.li a0,64"),
        ("rv64gc", "c.li a0,sym"),
        ("rv64gc", "c.addiw zero,1"),
        ("rv64gc", "c.add a0,zero"),
        ("rv64gc", "c.mv a0,zero"),
        ("rv64gc", "c.jr zero"),
        ("rv64gc", "c.jalr zero"),
        ("rv64gc", "c.lui sp,1"),
        ("rv64gc", "c.lui a0,32"),
        ("rv64gc", "c.lui a0,0"),
        ("rv32gc", "c.slli a0,32"),
        ("rv64gc", "c.srai t0,7"),
        ("rv64gc", "c.addi4spn a0,sp,0"),
        ("rv64gc", "c.addi4spn a0,sp,5"),
        ("rv64gc", "c.addi16sp sp,0"),
        ("rv64gc", "c.addi16sp sp,8"),
        ("rv64gc", "c.addi16sp a0,16"),
        ("rv64gc", "c.beqz t0,label"),
        ("rv64gc", "c.ldsp a0,8(a1)"),
        ("rv64gc", "c.lwsp zero,8(sp)"),
        ("rv64gc", "c.ld a0,256(a1)"),
        ("rv64gc", "c.sw a0,6(a1)"),
        ("rv64gc", "c.lw a0,4(sp)"),
        ("rv64gc", "c.flw fa0,4(a1)"),
        ("rv64id_zca", "c.fld fa0,0(a1)"),
        ("rv32i_zclsd", "c.sd a1,0(a0)"),
        ("rv64i_zcb", "c.mul a0,a1"),
        ("rv64i_zcb", "c.sext.h a0"),
        ("rv64i_zcb", "c.lh a0,1(a1)"),
        ("rv64i_zcb", "c.sb a0,4(a1)"),
        ("rv64i_zcmop", "c.mop.2"),
        ("rv64i_zcmop_zicfiss", "c.sspush x5"),
        ("rv64i_zcmp", "cm.mvsa01 s3,s3"),
        ("rv64i_zcmp", "cm.mva01s s8,s2"),
        ("rv64i_zcmp", "cm.push {ra,s0-s1},-16"),
        ("rv64i_zcmp", "cm.push {ra,s0-s0},-16"),
        ("rv64i_zcmp", "cm.push {ra,s0-s10},-96"),
        ("rv64i_zcmp", "cm.push {x1,x8-x9,x18-x18},-32"),
        ("rv64i_zcmp", "cm.pop {ra,s0-s11},1280"),
        ("rv64i_zcmp", "cm.popret {ra},-16"),
        ("rv32e_zcmp", "cm.push {ra,s0-s2},-16"),
        ("rv64i_zcmt", "cm.jt 32"),
        ("rv64i_zcmt", "cm.jalt 31"),
        ("rv64i_zcmt", "cm.jalt 256"),
    ] {
        let target = if isa.starts_with("rv32") {
            "riscv32"
        } else {
            "riscv64"
        };
        let src = format!(".option arch, {isa}\n{source}");
        errors_for(target, &src);
    }
}
