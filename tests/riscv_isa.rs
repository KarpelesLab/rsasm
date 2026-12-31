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
