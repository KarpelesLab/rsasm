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
