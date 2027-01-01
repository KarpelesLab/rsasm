//! AMD64 SFrame v3. Byte sequences checked against GNU as 2.46.1.
//! See tools/dwarf-diff/sframe.sh for a linked comparison with GNU ld.
#![cfg(feature = "x86")]

mod common;
use common::{assemble, errors, errors_for, hex, section};
use rsasm::assembler::{Assembler, Options};
use rsasm::section::SectionKind;

fn checked(src: &str, options: Options) -> Assembler {
    let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
    asm.assemble_str("frames.s", src);
    asm.finish();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm
}

fn has(asm: &Assembler, name: &str) -> bool {
    asm.sections
        .iter()
        .any(|s| asm.interner.get(s.name) == name)
}

#[test]
fn index_relocations_and_rows_follow_the_final_code_layout() {
    let src = r#"
        .cfi_startproc
        jmp 1f
        nop
1:      ret
        .cfi_endproc
        .cfi_startproc
        push %rbp
        .cfi_adjust_cfa_offset 8
        .cfi_rel_offset %rbp, 0
        mov %rsp,%rbp
        .cfi_def_cfa_register %rbp
        .cfi_remember_state
        leave
        .cfi_restore %rbp
        .cfi_def_cfa %rsp,8
        ret
        .cfi_restore_state
        nop
        ret
        .cfi_endproc
    "#;
    let asm = checked(src, Options::new().with_sframe(true));
    assert_eq!(
        section(&asm, ".eh_frame"),
        section(&assemble(src), ".eh_frame")
    );
    assert!(!has(&asm, ".debug_line"));
    let table = asm
        .sections
        .iter()
        .find(|s| asm.interner.get(s.name) == ".sframe")
        .unwrap();
    assert_eq!(table.kind, SectionKind::Elf(0x6fff_fff4));
    assert!(table.flags.alloc && !table.flags.write && !table.flags.exec);
    assert_eq!(table.align, 8);
    let relocations: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| r.section == table.id)
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    // R_X86_64_PC64 for each descriptor, including the relaxed jump.
    assert_eq!(relocations, [(28, 24, 0), (44, 24, 4)]);
    assert_eq!(
        hex(&section(&asm, ".sframe")),
        concat!(
            "e2 de 03 04 03 00 f8 00 02 00 00 00 06 00 00 00 ",
            "1f 00 00 00 00 00 00 00 20 00 00 00 ",
            "00 00 00 00 00 00 00 00 04 00 00 00 00 00 00 00 ",
            "00 00 00 00 00 00 00 00 08 00 00 00 08 00 00 00 ",
            "01 00 00 00 00 00 03 08 ",
            "05 00 00 00 00 00 03 08 01 05 10 f0 04 04 10 f0 05 03 08 06 04 10 f0"
        )
    );
}

#[test]
fn flexible_rules_cover_the_whole_function_and_terminal_row() {
    let src = r#"
        .cfi_sections .sframe
        .cfi_startproc
        nop
        .cfi_def_cfa %r10,0
        nop
        .cfi_escape 0x10, 6, 2, 0x76,0
        nop
        .cfi_escape 0xf,3,0x76,0x78,6
        nop
        .cfi_register %rip,%rcx
        nop
        .cfi_undefined %rip
        ret
        .cfi_endproc
    "#;
    let asm = checked(src, Options::new());
    assert!(!has(&asm, ".eh_frame"));
    // The frame uses an indirect CFA and FP, an implicit RA, a register
    // RA, and finally a zero-word row that stops unwinding.
    assert_eq!(
        hex(&section(&asm, ".sframe")[44..]),
        concat!(
            "06 00 00 01 00 00 04 39 08 01 04 51 00 ",
            "02 0a 51 00 00 33 00 03 0a 33 f8 00 33 00 ",
            "04 0c 33 f8 11 00 33 00 05 00"
        )
    );
}

#[test]
fn pc_width_follows_function_size_and_offsets_use_signed_widths() {
    for (size, code, width) in [(255, 0, 1), (256, 1, 2), (65535, 1, 2), (65536, 2, 4)] {
        let src = format!(
            ".cfi_sections .sframe\n.cfi_startproc\n.cfi_signal_frame\n.cfi_def_cfa_offset -128\n\
             .space {}\n.cfi_def_cfa_offset 128\n.cfi_offset %rbp,-32768\n\
             nop\n.cfi_def_cfa_offset 32768\nret\n.cfi_endproc\n",
            size - 2
        );
        let asm = checked(&src, Options::new());
        let bytes = section(&asm, ".sframe");
        assert_eq!(&bytes[44..49], &[3, 0, 0x80 | code, 0, 0]);
        let mut expected = vec![0; width];
        expected.extend([3, 0x80]);
        expected.extend_from_slice(&u32::to_le_bytes(size - 2)[..width]);
        expected.extend([0x25, 0x80, 0, 0, 0x80]);
        expected.extend_from_slice(&u32::to_le_bytes(size - 1)[..width]);
        expected.extend([0x45, 0, 0x80, 0, 0, 0, 0x80, 0xff, 0xff]);
        assert_eq!(&bytes[49..], expected);
    }
}

#[test]
fn section_selection_is_cumulative_with_an_explicit_override() {
    let src = ".cfi_startproc\nret\n.cfi_endproc\n\
               .cfi_sections .sframe, .debug_frame\n.cfi_startproc\nret\n.cfi_endproc\n\
               .cfi_sections\n.cfi_startproc\nret\n.cfi_endproc\n";
    assert_eq!(Options::new().sframe(), None);
    let asm = checked(src, Options::new());
    assert!(has(&asm, ".eh_frame") && has(&asm, ".debug_frame"));
    assert_eq!(&section(&asm, ".sframe")[8..12], &3u32.to_le_bytes());
    let suppressed = checked(src, Options::new().with_sframe(false));
    assert!(!has(&suppressed, ".sframe"));
    for name in [".debug_frame", ".eh_frame"] {
        assert_eq!(section(&suppressed, name), section(&asm, name));
    }
    let no_cfi = checked("nop\n", Options::new().with_sframe(true));
    assert!(!has(&no_cfi, ".sframe"));
}

#[test]
fn unsupported_rules_warn_and_leave_other_procedures_and_dwarf_intact() {
    let src = ".cfi_startproc\n.cfi_undefined %rbp\nret\n.cfi_endproc\n\
               .cfi_startproc\n.cfi_signal_frame\n.cfi_escape 0x0f,1,0xff\nret\n.cfi_endproc\n\
               .cfi_startproc\n.cfi_def_cfa_offset 2147483648\nret\n.cfi_endproc\n\
               .cfi_startproc\nret\n.cfi_endproc\n";
    let asm = checked(src, Options::new().with_sframe(true));
    let warnings = asm.diags.render(&asm.sm, false);
    assert!(warnings.contains("undefined frame") && warnings.contains("signal marker"));
    assert!(warnings.contains("signed 32-bit"));
    assert_eq!(
        section(&asm, ".eh_frame"),
        section(&assemble(src), ".eh_frame")
    );
    let table = section(&asm, ".sframe");
    assert_eq!(&table[8..16], &[2, 0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(&table[60..], &[0, 0, 0x80, 0, 0, 1, 0, 0, 0, 0, 0, 3, 8]);
}

#[test]
fn diagnostics_cover_wrong_target_duplicate_section_and_missing_dwarf() {
    let src = ".cfi_sections .sframe\n.cfi_startproc\nret\n.cfi_endproc\n";
    for arch in ["i386", "x32"] {
        assert!(errors_for(arch, src).contains("x86-64 ELF64"));
    }
    assert!(
        errors(&format!(".section .sframe,\"a\"\n.long 0\n.text\n{src}"))
            .contains("already defines")
    );
    assert!(errors(&src.replace("ret", ".cfi_label x\nret")).contains("requires a DWARF frame"));
}

#[test]
fn cli_switches_enable_sframe_independently_of_source_debugging() {
    let src = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("sframe-flags.s");
    std::fs::write(&src, ".cfi_startproc\nret\n.cfi_endproc\n").unwrap();
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_rsasm"))
            .args(["-a", "x86-64", "-o", "-"])
            .args(args)
            .arg(&src)
            .output()
            .unwrap()
    };
    let default = run(&[]);
    let enabled = run(&["--gsframe"]);
    assert!(enabled.status.success() && default.status.success());
    assert!(enabled.stdout.windows(8).any(|w| w == b".sframe\0"));
    assert!(enabled.stdout != default.stdout);
    for flags in [
        &["--gsframe=yes"][..],
        &["--gsframe-3"],
        &["-gsframe=no", "-gsframe"],
    ] {
        assert_eq!(run(flags).stdout, enabled.stdout);
    }
    assert_eq!(run(&["--gsframe-3", "--gsframe=no"]).stdout, default.stdout);
    for flags in [
        &["--gsframe=1"][..],
        &["--gsframe-2"],
        &["-f", "coff", "--gsframe"],
        &["-f", "bin", "--gsframe"],
    ] {
        let result = run(flags);
        assert!(
            !result.status.success() && String::from_utf8_lossy(&result.stderr).contains("SFrame")
        );
    }
    #[cfg(feature = "link")]
    {
        let result = run(&["--link", "--gsframe"]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("GNU ld"));
    }
    std::fs::remove_file(src).unwrap();
}
