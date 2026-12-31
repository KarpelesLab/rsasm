//! ISA strings, attributes and extension requirements. The versions and
//! implied extensions here match riscv64-elf-as 2.47, the minus forms
//! follow LLVM 22.
#![cfg(feature = "riscv")]

mod common;
use common::*;
use rsasm::arch::{CpuOption, lookup};
use rsasm::assembler::{Assembler, Options};
use rsasm::section::SectionId;

fn assemble(target: &str, march: &str, src: &str) -> Assembler {
    let options = Options::new().with_cpu_option(CpuOption::Arch, march);
    let mut asm = Assembler::new(lookup(target).unwrap(), options);
    asm.assemble_str("test.s", src);
    asm.finish();
    asm
}

#[track_caller]
fn object(march: &str, src: &str) -> Assembler {
    let target = if march.starts_with("rv32") || march.starts_with("rvi20u32") {
        "riscv32"
    } else {
        "riscv64"
    };
    let asm = assemble(target, march, src);
    assert!(
        !asm.diags.has_errors(),
        "{march} {src}\n{}",
        asm.diags.render(&asm.sm, false)
    );
    asm
}

fn arch_tag(asm: &Assembler) -> String {
    let tags = section(asm, ".riscv.attributes");
    assert_eq!(tags[16], 5);
    String::from_utf8(tags[17..tags.len() - 1].to_vec()).unwrap()
}

fn flags(asm: &Assembler) -> u32 {
    let elf = rsasm::output::elf::build(asm).unwrap();
    let at = if elf[4] == 1 { 36 } else { 48 };
    u32::from_le_bytes(elf[at..at + 4].try_into().unwrap())
}

#[test]
fn canonical_architectures_and_elf_flags() {
    for (arch, tag, ef, align) in [
        ("rv64i", "rv64i2p1", 0, 4),
        ("rv32i2", "rv32i2p0_zicsr2p0_zifencei2p0", 0, 4),
        ("rv32e", "rv32e1p9", 8, 4),
        ("rv64e2p0c", "rv64e2p0_c2p0_zca1p0", 9, 2),
        ("rv64im", "rv64i2p1_m2p0_zmmul1p0", 0, 4),
        ("rv32i_zcf", "rv32i2p1_f2p2_zicsr2p0_zca1p0_zcf1p0", 1, 2),
        (
            "rv64i_zcd",
            "rv64i2p1_f2p2_d2p2_zicsr2p0_zca1p0_zcd1p0",
            5,
            2,
        ),
        (
            "rv64i_zicntr_ztso",
            "rv64i2p1_zicntr2p0_zicsr2p0_ztso1p0",
            16,
            4,
        ),
        ("rv32ifc", "rv32i2p1_f2p2_c2p0_zicsr2p0_zca1p0_zcf1p0", 1, 2),
        (
            "rv32i_m2p0_a2p0",
            "rv32i2p1_m2p0_a2p0_zmmul1p0_zaamo1p0_zalrsc1p0",
            0,
            4,
        ),
        (
            "rv64gc",
            "rv64i2p1_m2p0_a2p1_f2p2_d2p2_c2p0_zicsr2p0_zifencei2p0_zmmul1p0_zaamo1p0_zalrsc1p0_zca1p0_zcd1p0",
            5,
            2,
        ),
        ("rv64ib", "rv64i2p1_b1p0_zba1p0_zbb1p0_zbs1p0", 0, 4),
        (
            "rv64iv",
            "rv64i2p1_f2p2_d2p2_v1p0_zicsr2p0_zve32f1p0_zve32x1p0_zve64d1p0_zve64f1p0_zve64x1p0_zvl128b1p0_zvl32b1p0_zvl64b1p0",
            4,
            4,
        ),
        ("rvi20u32", "rv32i2p1", 0, 4),
        ("rvi20u64_m", "rv64i2p1_m2p0_zmmul1p0", 0, 4),
    ] {
        let asm = object(arch, "nop");
        assert_eq!(arch_tag(&asm), tag, "{arch}");
        assert_eq!(flags(&asm), ef, "{arch}");
        assert_eq!(asm.sections[0].align, align, "{arch}");
        assert_eq!(
            asm.section_bytes(SectionId(0)).len(),
            align as usize,
            "{arch}"
        );
    }
}

#[test]
fn a_file_isa_overrides_the_command_line_before_code() {
    for spelling in ["arch", "Tag_RISCV_arch", "5"] {
        let src = format!(".attribute {spelling}, \"rv64im\"\nmul a0,a1,a2\nnop");
        let asm = object("rv64i", &src);
        assert_eq!(arch_tag(&asm), "rv64i2p1_m2p0_zmmul1p0");
        assert_eq!(
            hex(&asm.section_bytes(SectionId(0))),
            "33 85 c5 02 13 00 00 00"
        );
    }
    let asm = object(
        "rv64i",
        ".attribute arch, \"rv64id\"\n.attribute 5, \"rv64i\"\nnop",
    );
    assert_eq!(arch_tag(&asm), "rv64i2p1");
    assert_eq!(flags(&asm), 0);
    errors_for("riscv64", ".attribute arch, \"rv64i\"\nmul a0,a1,a2");
    errors_for("riscv64", "nop\n.attribute arch, \"rv64i\"");
    errors_for("riscv64", ".attribute arch, \"rv32i\"");
}

#[test]
fn option_arch_scopes_keep_the_file_isa() {
    let src = "nop
        .option push
        .option arch, +c, +m
        nop
        mul a0,a1,a2
        .option push
        .option arch, rv64i
        nop
        .option pop
        nop
        .option pop
        nop";
    let asm = object("rv64i", src);
    assert_eq!(arch_tag(&asm), "rv64i2p1");
    assert_eq!(flags(&asm), 1);
    assert_eq!(
        hex(&asm.section_bytes(SectionId(0))),
        "13 00 00 00 01 00 33 85 c5 02 13 00 00 00 01 00 13 00 00 00"
    );
    let asm = object(
        "rv64i",
        ".option push\n.option arch, +ztso,+d\n.option pop\nnop",
    );
    assert_eq!(flags(&asm), 16);
    let src = ".option push\n.option arch,+m\n.option pop\nmul a0,a1,a2";
    assert!(assemble("riscv64", "rv64i", src).diags.has_errors());
}

#[test]
fn local_extension_removal_preserves_implications() {
    let src = ".option arch, +v, -v\nfadd.d fa0,fa1,fa2";
    assert_eq!(
        hex(&object("rv64i", src).section_bytes(SectionId(0))),
        "53 f5 c5 02"
    );
    let src = ".option arch, -m\nmul a0,a0,a1";
    assert_eq!(
        hex(&object("rv64gc", src).section_bytes(SectionId(0))),
        "33 05 b5 02"
    );
    errors_for("riscv64", ".option arch,-m\ndiv a0,a0,a1");
    errors_for("riscv64", ".option arch,-m,-zmmul\nmul a0,a0,a1");
    errors_for("riscv64", ".option arch,-f");
    let src = ".option arch, -c\nnop\n.option norvc\nnop";
    assert_eq!(hex(&text_for("riscv64", src)), "01 00 13 00 00 00");
}

#[test]
fn split_subsets_control_each_instruction_and_alias() {
    for (no, yes, src) in [
        ("i", "i_zmmul", "mul a0,a1,a2"),
        ("i_zmmul", "im", "divuw a0,a1,a2"),
        ("i_zaamo", "i_zalrsc", "lr.w.aq a0,(a1)"),
        ("i_zaamo", "ia", "sc.d.rl a0,a1,(a2)"),
        ("i_zalrsc", "i_zaamo", "amoadd.d.aqrl a0,a1,(a2)"),
        ("i", "i_zicsr", "csrr a0,cycle"),
        ("i", "i_zicntr", "csrrw a0,frm,3"),
        ("i", "i2p0", "fence.i"),
        ("imafdc", "gc", "fence.i"),
        ("i", "if", "fmv.s.x fa0,a1"),
        ("i", "if", "fneg.s fa0,fa1"),
        ("if", "id", "fabs.d fa0,fa1"),
        ("if", "id", "fcvt.d.w fa0,a0"),
        ("if", "id", "fcvt.s.d fa0,fa1"),
        ("if", "id", "fmv.d.x fa0,a1"),
        ("if", "id", "fld fa0,sym,t0"),
    ] {
        let bad = assemble("riscv64", &format!("rv64{no}"), src);
        assert!(bad.diags.has_errors(), "{no}: {src}");
        object(&format!("rv64{yes}"), src);
    }
}

#[test]
fn compressed_float_memory_needs_its_own_subset() {
    for (arch, insn, want) in [
        (
            "rv64id_zca",
            "fld fa0,0(a0)\nfsd fa0,8(a0)",
            "07 35 05 00 27 34 a5 00",
        ),
        ("rv64i_zcd", "fld fa0,0(a0)\nfsd fa0,8(a0)", "08 21 08 a5"),
        (
            "rv32if_zca",
            "flw fa0,0(a0)\nfsw fa0,4(a0)",
            "07 25 05 00 27 22 a5 00",
        ),
        ("rv32i_zcf", "flw fa0,0(a0)\nfsw fa0,4(a0)", "08 61 48 e1"),
    ] {
        assert_eq!(
            hex(&object(arch, insn).section_bytes(SectionId(0))),
            want,
            "{arch}"
        );
    }
}

#[test]
fn embedded_base_limits_integer_registers_including_addresses() {
    object("rv32ef", "add x15,a5,x0\nlw a0,4(x15)\nfadd.s f31,f30,f29");
    for src in [
        "mv a6,a0",
        "lw a0,4(a6)",
        "jalr x16",
        "add a0,a1,t6",
        "sw x16,0(sp)",
    ] {
        let asm = assemble("riscv32", "rv32e", src);
        assert!(asm.diags.has_errors(), "{src}");
    }
}

#[test]
fn invalid_architectures_and_partial_updates_are_rejected() {
    for arch in [
        "",
        "rv64",
        "rv64m",
        "rv32i",
        "rv64ie",
        "rv64i2p",
        "rv64i_zicsr2p",
        "rv64i_zicsr2p1m",
        "rv64i_unknown",
        "rv64i_zcf",
        "rv64i_zclsd",
        "rv64eh",
        "rv64if_zfinx",
        "rv64idc_zcmp",
        "rv64i_zvl64b",
        "rv64i_",
        "rv64i2p999999999999",
        "rv64i_x",
        "RV64IM",
    ] {
        assert!(
            assemble("riscv64", arch, "nop").diags.has_errors(),
            "{arch}"
        );
    }
    for arg in [
        "",
        ",",
        ",+",
        ",-",
        ",+i",
        ",+e",
        ",-g",
        ",+ma",
        ",+m,",
        ", +m +a",
        ",rv64i,+m",
        ",rv32i",
        ",+zbad",
        ", -m2",
        ", +zicsr2p",
    ] {
        errors_for("riscv64", &format!(".option arch{arg}"));
    }
    let asm = assemble("riscv64", "rv64i", ".option arch,+m,+unknown\nmul a0,a1,a2");
    assert_eq!(asm.diags.error_count(), 2);
}

/// Representative words assembled identically by GNU as and LLVM 22.
#[test]
fn scalar_extension_encodings() {
    for (arch, source, expected) in [
        (
            "rv64ib_zbc",
            "sh1add a0,a1,a2
         add.uw a0,a1,a2
         sext.b a0,a1
         zext.h a0,a1
         zext.w a0,a1
         rev8 a0,a1
         ror a0,a1,63
         bclr a0,a1,4
         clmulr a0,a1,a2",
            "33 a5 c5 20 3b 85 c5 08 13 95 45 60 3b c5 05 08 3b 85 05 08 13 d5 85 6b 13 d5 f5 63 13 95 45 48 33 a5 c5 0a",
        ),
        (
            "rv32ib",
            "sh3add a0,a1,a2
         zext.h a0,a1
         rev8 a0,a1
         bseti a0,a1,31",
            "33 e5 c5 20 33 c5 05 08 13 d5 85 69 13 95 f5 29",
        ),
        (
            "rv64i_zbkb_zbkc_zbkx",
            "pack a0,a1,a2
         rol a0,a1,a2
         clmulh a0,a1,a2
         xperm4 a0,a1,a2",
            "33 c5 c5 08 33 95 c5 60 33 b5 c5 0a 33 a5 c5 28",
        ),
        (
            "rv64i_zicond_zawrs_zihintpause_zihintntl",
            "czero.eqz a0,a1,a2
         czero.nez a0,a1,a2
         wrs.nto
         wrs.sto
         pause
         ntl.p1
         ntl.all",
            "33 d5 c5 0e 33 f5 c5 0e 73 00 d0 00 73 00 d0 01 0f 00 00 01 33 00 20 00 33 00 50 00",
        ),
        (
            "rv64i_zicbom_zicboz_zicbop",
            "cbo.inval (a0)
         cbo.clean 0(sp)
         cbo.flush (t1)
         cbo.zero (a0)
         prefetch.i 32(a0)
         prefetch.r -2048(a0)
         prefetch.w 2016(a1)",
            "0f 20 05 00 0f 20 11 00 0f 20 23 00 0f 20 45 00 13 60 05 02 13 60 15 80 13 e0 35 7e",
        ),
        (
            "rv64i_zalasr_zacas",
            "lb.aq a0,(a1)
         sw.rl a0,(a1)
         ld.aqrl a0,(a1)
         sd.aqrl a0,(a1)
         amocas.q.aqrl a0,a2,(a3)",
            "2f 85 05 34 2f a0 a5 3a 2f b5 05 36 2f b0 a5 3e 2f c5 c6 2e",
        ),
        (
            "rv64i_zabha_zacas",
            "amoadd.b.aq a0,a1,(a2)
         amoswap.h.rl a0,a1,(a2)
         amocas.h.aqrl a0,a1,(a2)",
            "2f 05 b6 04 2f 15 b6 0a 2f 15 b6 2e",
        ),
        (
            "rv32i_zilsd_zacas",
            "ld a0,8(sp)
         sd a0,8(sp)
         amocas.d.aqrl a0,a2,(a3)",
            "03 35 81 00 23 34 a1 00 2f b5 c6 2e",
        ),
    ] {
        let asm = object(arch, source);
        assert_eq!(hex(&asm.section_bytes(SectionId(0))), expected, "{arch}");
    }
}

#[test]
fn scalar_width_subset_and_immediate_checks() {
    for (arch, op) in [
        ("rv64i", "sh1add a0,a1,a2"),
        ("rv32ib", "add.uw a0,a1,a2"),
        ("rv32ib", "bexti a0,a1,32"),
        ("rv64ib", "bset a0,a1,64"),
        ("rv64ib", "roriw a0,a1,32"),
        ("rv64ib", "binv a0,a1,-1"),
        ("rv64ib", "clmul a0,a1,a2"),
        ("rv64i_zbkc", "clmulr a0,a1,a2"),
        ("rv64i_zbkb", "clz a0,a1"),
        ("rv64i_zbkb", "zip a0,a1"),
        ("rv64i_zicbom", "cbo.zero (a0)"),
        ("rv64i_zicbom", "cbo.flush 4(a0)"),
        ("rv64i_zicbop", "prefetch.w 1(a1)"),
        ("rv64i_zicbop", "prefetch.i 2048(sp)"),
        ("rv64i_zicbop", "prefetch.r -2080(sp)"),
        ("rv64i_zabha", "amocas.b a0,a1,(a2)"),
        ("rv64i_zacas", "amocas.h a0,a1,(a2)"),
        ("rv64i_zacas", "amocas.q a1,a2,(a3)"),
        ("rv32i_zacas", "amocas.d a0,a1,(a3)"),
        ("rv32i_zacas", "amocas.q a0,a2,(a3)"),
        ("rv64i_zalasr", "lb.rl a0,(a1)"),
        ("rv64i_zalasr", "lb.aq.aq a0,(a1)"),
        ("rv64i_zalasr", "sd.rl a0,8(a1)"),
        ("rv64ia", "lr.w a0,%lo(0)(a1)"),
        ("rv32i_zilsd", "ld a1,0(sp)"),
        ("rv32i_zilsd", "sd a1,0(sp)"),
        ("rv32i_zilsd", "ld zero,sym"),
        ("rv32i_zilsd", "sd a0,sym,zero"),
    ] {
        let target = if arch.starts_with("rv32") {
            "riscv32"
        } else {
            "riscv64"
        };
        assert!(assemble(target, arch, op).diags.has_errors(), "{arch} {op}");
    }
    let src = ".option arch,rv64i\nsext.h a0,a1\n.option arch,+zbb\nsext.h a0,a1";
    assert_eq!(text_for("riscv64", src).len(), 12);
}

#[test]
fn a_target_isa_matches_explicit_march_and_can_be_overridden() {
    for isa in [
        "rv32i",
        "rv32imac",
        "rv32g",
        "rv64i",
        "rv64gc",
        "rv64i_zmmul",
        "rva23u64",
    ] {
        let implicit = assemble_for(isa, "nop");
        let explicit = object(isa, "nop");
        assert_eq!(arch_tag(&implicit), arch_tag(&explicit), "{isa}");
        assert_eq!(flags(&implicit), flags(&explicit), "{isa}");
        assert_eq!(
            implicit.section_bytes(SectionId(0)),
            explicit.section_bytes(SectionId(0)),
            "{isa}"
        );
    }
    errors_for("rv64i", "mul a0,a1,a2");
    assert_eq!(text_for("rv64g", "mul a0,a1,a2").len(), 4);
    let asm = assemble("rv64gc", "rv64i", "nop");
    assert_eq!(flags(&asm), 0);
    assert_eq!(arch_tag(&asm), "rv64i2p1");
}

#[test]
fn privileged_shadow_stack_mop_and_scalar_crypto_encodings() {
    // GNU as 2.47. The H loads must retain their fixed rs2 selector.
    for (arch, src, expected) in [
        (
            "rv64i",
            "hret\nuret\nsfence.vma\nsfence.vma a0\nsfence.vma a1,a2",
            "73 00 20 20 73 00 20 00 73 00 00 12 73 00 05 12 73 80 c5 12",
        ),
        (
            "rv64ih",
            "hfence.vvma\nhfence.gvma a0\nhfence.vvma a1,a2\nhlv.bu a0,0(a1)\nhlvx.wu a5,(a7)\nhlv.d a5,(a1)\nhsv.d a2,(a4)",
            "73 00 00 22 73 00 05 62 73 80 c5 22 73 c5 15 60 f3 c7 38 68 f3 c7 05 6c 73 40 c7 6e",
        ),
        (
            "rv32i_svinval",
            "hinval.gvma a3,a4\nhinval.vvma a4,a5\nsinval.vma a3,a6\nsfence.w.inval\nsfence.inval.ir",
            "73 80 e6 66 73 00 f7 26 73 80 06 17 73 00 00 18 73 00 10 18",
        ),
        (
            "rv32i_smrnmi_smctr",
            "mnret\nsctrclr",
            "73 00 20 70 73 00 40 10",
        ),
        ("rv64i_ssctr", "sctrclr", "73 00 40 10"),
        (
            "rv64i_zimop",
            "mop.r.0 a0,a1\nmop.r.31 a7,t6\nmop.rr.0 a0,a1,a2\nmop.rr.7 a3,a4,a5",
            "73 c5 c5 81 f3 c8 ff cd 73 c5 c5 82 f3 46 f7 ce",
        ),
        (
            "rv64i_zicfilp",
            "lpad 0\nlpad 0xfffff\ntail target",
            "17 00 00 00 17 f0 ff ff 97 03 00 00 67 80 03 00",
        ),
        (
            "rv32i_zicfiss",
            "ssrdp a1\nsspush x1\nsspush x5\nsspopchk x1\nsspopchk x5\nssamoswap.w.aqrl a3,a2,(a1)",
            "f3 45 c0 cd 73 40 10 ce 73 40 50 ce 73 c0 c0 cd 73 c0 c2 cd af a6 c5 4e",
        ),
        (
            "rv64ic_zicfiss_zcmop",
            "sspush ra\nsspush t0\nsspopchk ra\nsspopchk t0\nssamoswap.d.rl a3,a2,(a1)",
            "81 60 73 40 50 ce 73 c0 c0 cd 81 62 af b6 c5 4a",
        ),
        (
            "rv32i_zk",
            "aes32dsi a0,a1,a2,3\naes32esmi a3,a4,a5,1\nsha512sig1l a7,a6,a5\nsha256sum1 a4,a3",
            "33 85 c5 ea b3 06 f7 66 b3 08 f8 56 13 97 16 10",
        ),
        (
            "rv64i_zk",
            "aes64ds a1,a2,a3\naes64es a2,a3,a4\naes64ks1i a1,a0,10\naes64ks2 a3,a4,a5\nsha512sig0 a6,t0",
            "b3 05 d6 3a 33 86 e6 32 93 15 a5 31 b3 06 f7 7e 13 98 62 10",
        ),
        (
            "rv64i_zks",
            "sm4ed a0,a1,a2,0\nsm4ks a7,a6,a5,3\nsm3p0 a3,a1\nsm3p1 a2,a6",
            "33 85 c5 30 b3 08 f8 f4 93 96 85 10 13 16 98 10",
        ),
        (
            "rv64i_zkne",
            "aes64ks1i a1,a0,10\naes64ks2 a3,a4,a5",
            "93 15 a5 31 b3 06 f7 7e",
        ),
        (
            "rv64i_zknd",
            "aes64ks1i a1,a0,10\naes64ks2 a3,a4,a5",
            "93 15 a5 31 b3 06 f7 7e",
        ),
    ] {
        let asm = object(arch, src);
        assert_eq!(hex(&asm.section_bytes(SectionId(0))), expected, "{arch}");
    }
}

#[test]
fn landing_pad_relocations_and_tail_scratch_are_scoped_by_isa() {
    let asm = object(
        "rv64i",
        "
tail target
.option push
.option arch,+zicfilp
lpad %hi(target)
tail target
.option pop
tail target
",
    );
    assert_eq!(
        hex(&asm.section_bytes(SectionId(0))),
        "17 03 00 00 67 00 03 00 17 00 00 00 97 03 00 00 67 80 03 00 17 03 00 00 67 00 03 00"
    );
    assert!(asm.relocs.iter().any(|r| r.offset == 8 && r.kind == 26));
    let asm = object(
        "rv64ic_zicfiss_zcmop",
        ".option norvc\nsspush ra\nsspopchk t0",
    );
    assert_eq!(
        hex(&asm.section_bytes(SectionId(0))),
        "73 40 10 ce 73 c0 c2 cd"
    );
}

#[test]
fn privileged_and_scalar_operands_follow_the_selected_extension() {
    for (arch, op) in [
        ("rv64i", "hlv.b a0,(a1)"),
        ("rv64ih", "hlv.h a0,2(a2)"),
        ("rv64ih", "hlv.h.aq a0,(a2)"),
        ("rv64ih", "hsv.w a0,%lo(x)(a2)"),
        ("rv32ih", "hlv.wu a0,(a1)"),
        ("rv32ih", "hsv.d a0,(a1)"),
        ("rv64ih", "hfence.vvma a0,a1,a2"),
        ("rv64ih", "hinval.vvma a2,a3"),
        ("rv32i_svinval", "sinval.vma a0"),
        ("rv32i_svinval", "sfence.w.inval a1"),
        ("rv64i", "mnret"),
        ("rv64i", "sctrclr"),
        ("rv64i", "mop.r.0 a0,a1"),
        ("rv64i_zimop", "mop.r.32 a0,a1"),
        ("rv64i_zimop", "mop.rr.8 a0,a1,a2"),
        ("rv64i_zimop", "ssrdp a0"),
        ("rv64i_zicfiss", "sspush zero"),
        ("rv64i_zicfiss", "sspopchk sp"),
        ("rv64i_zicfiss", "ssamoswap.w a2,a3,4(a0)"),
        ("rv32i_zicfiss", "ssamoswap.d a2,a3,(a0)"),
        ("rv64i_zicfilp", "lpad -1"),
        ("rv64i_zicfilp", "lpad 0x100000"),
        ("rv64i_zicfilp", "lpad missing"),
        ("rv64i_zkne", "aes64ks1i a0,a1,11"),
        ("rv64i_zkne", "aes64im a0,a1"),
        ("rv64i_zknd", "aes64es a0,a1,a2"),
        ("rv32i_zkne", "aes32esi a0,a1,a2,4"),
        ("rv32i_zkne", "aes32esi a0,a1,a2,-1"),
        ("rv64i_zks", "sm4ed a0,a1,a2,4"),
        ("rv32i_zknh", "sha512sig1 a0,a1"),
        ("rv64i_zknh", "sha512sig1h a0,a1,a2"),
    ] {
        let target = if arch.starts_with("rv32") {
            "riscv32"
        } else {
            "riscv64"
        };
        assert!(assemble(target, arch, op).diags.has_errors(), "{arch} {op}");
    }
}

#[test]
fn explicit_instruction_formats_keep_their_width() {
    // LLVM 22 and GNU as 2.47 agree on these encodings with relaxation off.
    for (arch, source, expected) in [
        (
            "rv32imafdc",
            "
        .option norelax
start:
        .insn cr  C2, 8, a0, a1
        .insn ci  C1, 0, a0, 4
        .insn ciw C0, 0, a1, 1
        .insn css C2, 6, a0, 1
        .insn cl  C0, 2, a0, 1(a1)
        .insn cs  C0, 6, a0, 1(a1)
        .insn ca  C1, 35, 3, a0, a1
        .insn cb  C1, 6, a1, start
        .insn cj  C1, 5, start
",
            "2e 85 11 05 2c 00 aa c0 a8 41 a8 c1 6d 8d ed d9 c5 bf",
        ),
        (
            "rv64imafdc",
            "
        .option norelax
start:
        .insn r  OP, 0, 0, a0, a1, a2
        .insn r4 MADD, 0, 3, fa0, a1, fa2, a3
        .insn i  OP_IMM, 0, a0, a0, 1
        .insn i  LOAD, 2, a0, 4(sp)
        .insn s  STORE, 2, a1, -4(sp)
        .insn u  LUI, a0, 0xfff
        .insn b  BRANCH, 0, a0, zero, start
        .insn j  JAL, zero, start
        .insn r  OP_VE, 2, 93, x4, x12, x8
        .insn 2, 1
        .insn 4, 0x13
        .insn 6, 0x1f
        .insn 8, 0x3f
",
            "33 85 c5 00 43 85 c5 6e 13 05 15 00 03 25 41 00 23 2e b1 fe 37 f5 ff 00 e3 04 05 fe 6f f0 5f fe 77 22 86 ba 01 00 13 00 00 00 1f 00 00 00 00 00 3f 00 00 00 00 00 00 00",
        ),
    ] {
        let a = object(arch, source);
        assert_eq!(hex(&a.section_bytes(SectionId(0))), expected);
    }
}

#[test]
fn raw_instruction_length_is_encoded_in_the_first_parcel() {
    // The first parcel gives lengths from 16 through 176 bits.
    for (width, first) in [
        (2, 1u16),
        (4, 0x13),
        (6, 0x1f),
        (8, 0x3f),
        (10, 0x7f),
        (12, 0x107f),
        (14, 0x207f),
        (16, 0x307f),
        (18, 0x407f),
        (20, 0x507f),
        (22, 0x607f),
    ] {
        let mut expected = vec![0u8; width];
        expected[..2].copy_from_slice(&first.to_le_bytes());
        let text = format!(".insn 0x{first:x}\n.insn {width}, 0x{first:x}\n");
        let a = object("rv64ic", &text);
        assert_eq!(a.section_bytes(SectionId(0)), expected.repeat(2));
    }
    let a = object(
        "rv64ic",
        ".insn 10,0x8000000000000000007f\n.insn 0xfedcba98765432100123456789abcdef55aa33cc607f",
    );
    assert_eq!(
        hex(&a.section_bytes(SectionId(0))),
        "7f 00 00 00 00 00 00 00 00 80 7f 60 cc 33 aa 55 ef cd ab 89 67 45 23 01 10 32 54 76 98 ba dc fe"
    );
}

#[test]
fn instruction_directive_carries_fixups_and_isa_state() {
    let a = object(
        "rv64ic",
        "
.insn u LUI, a0, %hi(ext)
.insn i OP_IMM, 0, a0, a0, %lo(ext)
.insn s STORE, 2, a0, %lo(ext)(a1)
.insn j JAL, a0, ext
",
    );
    let relocs = a
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind))
        .collect::<Vec<_>>();
    assert_eq!(
        relocs,
        [
            (0, 26),
            (0, 51),
            (4, 27),
            (4, 51),
            (8, 28),
            (8, 51),
            (12, 17)
        ]
    );
    let a = object(
        "rv32ifc",
        ".insn cl C0,0,fa0,2(fa1)\n.insn ca C1,63,3,x8,x9",
    );
    assert_eq!(hex(&a.section_bytes(SectionId(0))), "c8 01 65 fc");
    let a = object("rv32ic", ".insn cb C1,6,a0,1f\n.space 300\n1:");
    assert_eq!(a.section_bytes(SectionId(0)).len(), 304);
}

#[test]
fn instruction_directive_checks_formats_registers_and_literal_lengths() {
    for (arch, insn) in [
        ("rv32i", ""),
        ("rv64i", "unknown"),
        ("rv64i", "r, 0x00000013"),
        ("rv64i", "4, reg"),
        ("rv64i", "4 5"),
        ("rv64i", "4, 5, 6"),
        ("rv64i", "4, 1"),
        ("rv64i", "2, 0x13"),
        ("rv64i", "0x100000000001f"),
        ("rv64i", "8, 0x1000000000000003f"),
        ("rv64i", "0x10000000000000000007f"),
        (
            "rv64i",
            "22, 0x10000000000000000000000000000000000000000607f",
        ),
        ("rv64i", "i OP_IMM,8,a0,a1,1"),
        ("rv64i", "r OP,0,128,x1,x2,x3"),
        ("rv64i", "r 1,0,0,x1,x2,x3"),
        ("rv64i", "r4 MADD,1,4,x1,x2,x3,x4"),
        ("rv64i", "r OP,0,0,fa0,a1,a2"),
        ("rv32e", "r OP,0,0,x16,a1,a2"),
        ("rv64i", "i LOAD,2,x1,2048(x2)"),
        ("rv64i", "u LUI,a0,-1"),
        ("rv64i", "cr C2,8,x1,x2"),
        ("rv32ic", "cr C2,8,fa0,fa1"),
        ("rv32ic", "ci C1,0,a0,32"),
        ("rv32ic", "ciw C0,0,t0,3"),
        ("rv32ic", "css C2,1,a0,64"),
        ("rv32ic", "ca C1,64,0,s0,s1"),
        ("rv32ic", "cl C0,2,a0,32(a1)"),
        ("rv32ic", "cl C0,2,a0,1(t1)"),
        ("rv32ic", "cj 3,5,target"),
    ] {
        let target = if arch.starts_with("rv32") {
            "riscv32"
        } else {
            "riscv64"
        };
        let src = format!(".insn {insn}");
        assert!(
            assemble(target, arch, &src).diags.has_errors(),
            "{arch} {src}"
        );
    }
}
