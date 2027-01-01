//! DWARF line tables and call frame information.
//!
//! Every expected byte string and relocation here came out of a reference
//! run: GNU as 2.47 (`x86_64-elf-as` from tools/oracles, with
//! `--nocompress-debug-sections`) for x86-64, llvm-mc 22 for AArch64 and
//! SPARC, dumped with `llvm-objcopy --dump-section` and `llvm-readelf -r`.
//! tools/dwarf-diff/run.sh compares whole sections against both references
//! across every target; these pin a few of those results without them.

mod common;

#[allow(unused_imports)]
use common::*;
#[allow(unused_imports)]
use rsasm::assembler::{Assembler, Options};

/// Assembles `src` as `test.s`, with `-g` if `debug_source`.
#[allow(dead_code)]
fn assemble_with(arch: &str, src: &str, debug_source: bool) -> Assembler {
    let arch = rsasm::arch::lookup(arch).expect("backend in this build");
    let options = Options::new().with_debug_source(debug_source);
    let mut asm = Assembler::new(arch, options);
    asm.assemble_str("test.s", src);
    asm.finish();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm
}

#[allow(dead_code)]
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The relocations against a section, as (offset, type).
#[allow(dead_code)]
fn relocs_in(asm: &Assembler, name: &str) -> Vec<(u64, u32)> {
    asm.relocs
        .iter()
        .filter(|r| asm.interner.get(asm.section(r.section).name) == name)
        .map(|r| (r.offset, r.kind))
        .collect()
}

#[allow(dead_code)]
const LINES: &str = "\t.file 1 \"a.c\"\n\t.text\nf:\n\t.loc 1 1 0\n\tnop\n\t.loc 1 2 0\n\tnop\n\tnop\n\t.loc 1 3 4\n\tnop\n";

#[cfg(feature = "x86")]
#[test]
fn gnu_line_table_is_version_3() {
    let asm = assemble_with("x86-64", LINES, false);
    assert_eq!(
        section(&asm, ".debug_line"),
        unhex(
            "3500000003001a0000000101fb0e0d00010101010000000100000100612e630000000000\
             0009020000000000000000012105042f0201000101"
        )
    );
    // R_X86_64_64 for the sequence's address.
    assert_eq!(relocs_in(&asm, ".debug_line"), [(0x27, 1)]);
}

#[cfg(any(feature = "x86", feature = "aarch64"))]
#[test]
fn explicit_file_numbers_can_arrive_out_of_order_without_allocating_the_gaps() {
    let src = corpus_case(
        include_str!("../tools/dwarf-diff/common.txt"),
        "file slots declared out of order",
    );
    let check = |arch| {
        let asm = assemble_with(arch, src, false);
        let bytes = section(&asm, ".debug_line");
        let positions = ["first.c", "second.h", "third.h"].map(|s| {
            bytes
                .windows(s.len())
                .position(|w| w == s.as_bytes())
                .unwrap()
        });
        assert!(positions[0] < positions[1] && positions[1] < positions[2]);

        let sparse = ".file 4294967295 \"last.c\"\n.loc 4294967295 3\nnop\n";
        let asm = assemble_for(arch, sparse);
        assert_eq!(asm.diags.error_count(), 1);
        let err = asm.diags.render(&asm.sm, false);
        assert!(
            err.contains("unassigned file numbers 1 through 4294967294"),
            "{err}"
        );
    };
    #[cfg(feature = "x86")]
    check("x86-64");
    #[cfg(feature = "aarch64")]
    check("aarch64");
}

#[cfg(feature = "x86")]
#[test]
fn dwarf_line_operands_do_not_wrap_into_other_files_or_rows() {
    for stmt in [
        ".file 4294967296 \"overflow.c\"",
        ".loc 4294967297 2",
        ".loc 1 4294967296",
        ".loc 1 1 4294967296",
        ".loc 1 1 isa 4294967296",
        ".loc 1 1 discriminator 4294967296",
        ".loc 1 -9223372036854775808",
    ] {
        let src = format!(".file 1 \"a.c\"\n{stmt}\nnop\n");
        let err = errors_for("x86-64", &src);
        assert!(err.contains("exceeds 32 bits"), "{stmt}: {err}");
    }
    let err = errors_for("x86-64", ".file 1 \"a.c\"\n.loc 1 4 -5\nnop\n");
    assert!(err.contains("column position less than zero"), "{err}");
}

#[cfg(feature = "aarch64")]
#[test]
fn gcc_root_file_slots_and_views_survive_on_llvm_targets() {
    for name in ["f.c", "/tmp/compiler/f.c"] {
        let src = format!(
            ".file 0 \"/tmp/compiler\" \"{name}\"\n.file 1 \"{name}\"\n.file 2 \"g.h\"\n\
             .loc 1 2 view -0\n.loc 1 3 view .LVU1\n.loc 2 4 view .LVU2\nnop\n\
             .loc 0 5 view .LVU3\nnop\n.data\n.uleb128 .LVU1, .LVU2, .LVU3\n"
        );
        let asm = assemble_with("aarch64", &src, false);
        // The same view numbers as GNU as, including the reset at the next PC.
        assert_eq!(section(&asm, ".data"), [1, 2, 0]);
        let line = section(&asm, ".debug_line");
        assert_eq!(&line[4..6], &[5, 0]);
        // Three five-byte file entries in the DWARF 5 line table header.
        let header_len = u32::from_le_bytes(line[8..12].try_into().unwrap()) as usize;
        assert_eq!(line[12 + header_len - 16], 3);
        let bad = src.replace("view .LVU1", "view 0");
        assert!(errors_for("aarch64", &bad).contains("view number mismatch"));
    }
    let gap = ".file 0 \"f.c\"\n.file 2 \"f.c\"\n.loc 2 1\nnop\n";
    assert!(errors_for("aarch64", gap).contains("unassigned file number 1"));
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_line_table_is_version_4() {
    let asm = assemble_with("aarch64", LINES, false);
    assert_eq!(
        section(&asm, ".debug_line"),
        unhex(
            "3600000004001b000000010101fb0e0d00010101010000000100000100612e630000000000\
             0009020000000000000000014b0504830204000101"
        )
    );
}

#[cfg(feature = "x86")]
#[test]
fn gnu_eh_frame() {
    let src = "\t.text\nf:\n\t.cfi_startproc\n\tpushq %rbp\n\t.cfi_def_cfa_offset 16\n\
               \t.cfi_offset %rbp, -16\n\tpopq %rbp\n\t.cfi_def_cfa_offset 8\n\tret\n\
               \t.cfi_endproc\n";
    let asm = assemble_with("x86-64", src, false);
    assert_eq!(
        section(&asm, ".eh_frame"),
        unhex(
            "1400000000000000017a5200017810011b0c0708900100001c0000001c000000000000000300\
             000000410e108602410e0800000000000000"
        )
    );
    // R_X86_64_PC32 for the FDE's start.
    assert_eq!(relocs_in(&asm, ".eh_frame"), [(0x20, 2)]);
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_debug_frame() {
    let src = "\t.cfi_sections .debug_frame\n\t.text\nf:\n\t.cfi_startproc\n\
               \tstp x29, x30, [sp, #-16]!\n\t.cfi_def_cfa_offset 16\n\t.cfi_offset w30, -8\n\
               \t.cfi_offset w29, -16\n\tldp x29, x30, [sp], #16\n\t.cfi_def_cfa_offset 0\n\
               \tret\n\t.cfi_endproc\n";
    let asm = assemble_with("aarch64", src, false);
    assert_eq!(
        section(&asm, ".debug_frame"),
        unhex(
            "14000000ffffffff04000800017c1e0c1f00000000000000240000000000000000000000000000\
             000c00000000000000440e109e029d04440e00000000000000"
        )
    );
    // R_AARCH64_ABS32 for the CIE pointer, R_AARCH64_ABS64 for the start.
    assert_eq!(relocs_in(&asm, ".debug_frame"), [(0x1c, 258), (0x20, 257)]);
}

#[cfg(feature = "x86")]
#[test]
fn gnu_describes_the_source_with_g() {
    let asm = assemble_with("x86-64", "\t.text\n\tnop\n\n\tnop\n", true);
    assert_eq!(
        section(&asm, ".debug_line"),
        unhex(
            "3200000002001a0000000101fb0e0a00010101010000000100746573742e73000000000000\
             09020000000000000000101f0201000101"
        )
    );
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_describes_the_source_with_g() {
    let asm = assemble_with("aarch64", "\t.text\n\tnop\n\n\tnop\n", true);
    assert_eq!(
        section(&asm, ".debug_line"),
        unhex(
            "3600000004001e000000010101fb0e0d00010101010000000100000100746573742e7300000000\
             000009020000000000000000134c0204000101"
        )
    );
}

#[cfg(any(feature = "x86", feature = "aarch64"))]
fn mapped_source(arch: &str, version: u8, src: &str) -> Assembler {
    let pwd = std::env::current_dir().unwrap();
    let options = Options::new()
        .with_debug_source(true)
        .with_dwarf_version(version)
        .with_debug_prefix_map(pwd.to_string_lossy(), "/work")
        .with_debug_prefix_map("build/tree", "/earlier")
        .with_debug_prefix_map("build", "/src")
        .with_debug_prefix_map("/src", "/second-pass")
        .with_debug_prefix_map("main", "other");
    let mut asm = Assembler::new(rsasm::arch::lookup(arch).unwrap(), options);
    asm.assemble_str("build/tree/main.s", src);
    asm.finish();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm
}

#[cfg(feature = "x86")]
#[test]
fn gnu_debug_prefix_maps_use_the_last_match_once() {
    for version in [2, 3, 4, 5] {
        let asm = mapped_source("x86-64", version, "nop\n");
        let strings = section(&asm, ".debug_str");
        assert!(strings.starts_with(b"/src/tree/main.s\0/work\0"));
        if version == 5 {
            assert_eq!(
                section(&asm, ".debug_line_str"),
                b"/work\0/src/tree\0main.s\0"
            );
        } else {
            let line = section(&asm, ".debug_line");
            let expected = b"/src/tree\0\0main.s\0";
            assert!(line.windows(expected.len()).any(|s| s == expected));
        }
    }
}

#[cfg(feature = "x86")]
#[test]
fn gnu_debug_prefix_maps_include_numbered_file_directories() {
    let src = ".file 0 \"build/out\" \"main.c\"\n.file 1 \"build/tree/a.c\"\n\
               .file 2 \"builder\" \"b.h\"\n.loc 1 1 0\nnop\n";
    let asm = mapped_source("x86-64", 5, src);
    // GNU as matches a text prefix even within a directory component.
    assert_eq!(
        section(&asm, ".debug_line_str"),
        b"/src/out\0/src/tree\0/srcer\0main.c\0a.c\0b.h\0"
    );
    assert!(section(&asm, ".debug_str").starts_with(b"main.c\0/work\0"));
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_debug_prefix_maps_cover_split_and_full_paths() {
    for version in [4, 5] {
        let asm = mapped_source("aarch64", version, "nop\n");
        let info = section(&asm, ".debug_info");
        let expected = b"/src/tree/main.s\0/work\0";
        assert!(info.windows(expected.len()).any(|s| s == expected));
        if version == 5 {
            assert_eq!(
                section(&asm, ".debug_line_str"),
                b"/work\0/src/tree/main.s\0"
            );
        } else {
            let line = section(&asm, ".debug_line");
            let expected = b"/src/tree\0\0main.s\0";
            assert!(line.windows(expected.len()).any(|s| s == expected));
        }
    }
}

#[cfg(any(feature = "x86", feature = "aarch64"))]
#[test]
fn removing_a_debug_directory_keeps_the_file_table_and_relative_unit_name() {
    let pwd = std::env::current_dir().unwrap();
    let source_dir = format!("{}/build/tree", pwd.to_string_lossy());
    for version in [2, 3, 4, 5] {
        for arch in ["x86-64", "aarch64"]
            .into_iter()
            .filter_map(rsasm::arch::lookup)
        {
            let options = Options::new()
                .with_debug_source(true)
                .with_dwarf_version(version)
                .with_debug_prefix_map(pwd.to_string_lossy(), "")
                .with_debug_prefix_map(&source_dir, "");
            let mut asm = Assembler::new(arch, options);
            asm.assemble_str(&format!("{source_dir}/main.s"), "nop\n");
            asm.finish();
            assert!(
                !asm.diags.has_errors(),
                "{}",
                asm.diags.render(&asm.sm, false)
            );
            let gnu = asm.target().name() == "x86-64";
            let unit = section(&asm, if gnu { ".debug_str" } else { ".debug_info" });
            let expected = b"./main.s\0.\0";
            assert!(unit.windows(expected.len()).any(|s| s == expected));
            if version < 5 {
                let line = section(&asm, ".debug_line");
                let expected = b".\0\0main.s\0\x01";
                assert!(line.windows(expected.len()).any(|s| s == expected));
            } else if gnu {
                assert_eq!(section(&asm, ".debug_line_str"), b".\0.\0main.s\0");
            } else {
                assert_eq!(section(&asm, ".debug_line_str"), b".\0./main.s\0");
            }
        }
    }
}

#[cfg(feature = "sparc")]
#[test]
fn sparc_register_saves_must_be_exact_in_units_of_the_cie_data_alignment() {
    // DW_CFA_offset stores an integer factor. Rounding -12 to -8 on V9
    // would tell an unwinder to read a different register's save slot.
    let src = ".cfi_startproc\n.cfi_offset %g1, -12\nnop\n.cfi_endproc";
    assemble_with("sparc", src, false);
    assert!(errors_for("sparcv9", src).contains("multiple of 8"));
}

#[cfg(feature = "powerpc")]
#[test]
fn powerpc64_does_not_round_word_saves_to_doublewords() {
    let src = ".cfi_startproc\n.cfi_offset lr, 4\n.cfi_offset r31, -4\nnop\n.cfi_endproc";
    assemble_with("powerpc", src, false);
    for arch in ["powerpc64", "powerpc64le"] {
        assert_eq!(errors_for(arch, src).matches("multiple of 8").count(), 2);
    }
}

/// llvm-mc picks SPARC's unaligned data relocation by the offset of the field
/// in its fragment, and each sequence of a line table starts a fragment.
#[cfg(feature = "sparc")]
#[test]
fn sparc_sequence_addresses_are_aligned_within_their_fragment() {
    let src = "\t.file 1 \"a.c\"\n\t.file 2 \"b.c\"\n\t.text\n\t.loc 1 1\n\tnop\n\
               \t.section .text.b,\"ax\",%progbits\n\t.loc 2 2 200\n\tnop\n\tnop\n\
               \t.data\n\t.loc 1 3\n\t.long 1\n";
    let asm = assemble_with("sparc", src, false);
    // R_SPARC_UA32, R_SPARC_32, R_SPARC_UA32.
    assert_eq!(
        relocs_in(&asm, ".debug_line"),
        [(0x2f, 23), (0x41, 3), (0x4e, 23)]
    );
}

#[cfg(feature = "v850")]
#[test]
fn cfi_is_an_error_where_the_reference_has_none() {
    let e = errors_for("v850", "\t.text\n\t.cfi_startproc\n\tnop\n\t.cfi_endproc\n");
    assert!(e.contains("CFI is not supported for this target"), "{e}");
}

#[test]
fn corpus_headers_accept_both_checkout_line_endings() {
    for newline in ["\n", "\r\n"] {
        let source = format!(".ascii \"=== text\"{newline}");
        let corpus = format!("=== first{newline}{source}=== second{newline}nop");
        assert_eq!(corpus_case(&corpus, "first"), source);
        assert_eq!(corpus_case(&corpus, "second"), "nop");
    }
}

#[cfg(feature = "x86")]
#[test]
fn cfi_escape_emits_fixed_fields_and_relocations_in_both_frame_sections() {
    let source = corpus_case(
        include_str!("../tools/dwarf-diff/x86-64.txt"),
        "escape widths and relocations after branch relaxation",
    );
    let asm = assemble_with("x86-64", source, false);
    // The jump grew from two to five bytes, making 2f-1b equal to 206.
    let expected = unhex("2ece003412785634128877665544332211ce00");
    for (name, offset) in [(".eh_frame", 42), (".debug_frame", 49)] {
        assert!(section(&asm, name)[offset..].starts_with(&expected));
        let fields: Vec<_> = asm
            .relocs
            .iter()
            .filter(|r| {
                asm.interner.get(asm.section(r.section).name) == name && r.offset >= offset as u64
            })
            .map(|r| (r.offset - offset as u64, r.kind, r.addend))
            .collect();
        assert_eq!(
            fields,
            [
                (19, 14, 0),
                (20, 12, 2),
                (22, 10, 0),
                (26, 1, 0),
                (34, 9, 0)
            ]
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn cfi_escape_encodes_leb128_after_branch_relaxation() {
    let source = corpus_case(
        include_str!("../tools/dwarf-diff/x86-64.txt"),
        "escape LEB128 and relaxed code distances",
    );
    let asm = assemble_with("x86-64", source, false);
    // The five-byte jump makes the signed and unsigned distances -195 and 195.
    let expected = unhex("2ec301bd7e808001ffffffffffffffffff018001bf7f");
    for (name, offset) in [(".eh_frame", 43), (".debug_frame", 50)] {
        assert!(section(&asm, name)[offset..].starts_with(&expected));
    }
    let src = ".cfi_startproc\nnop\n.cfi_escape uleb128(0x10000000000000000)\n.cfi_endproc\n";
    let asm = assemble_with("x86-64", src, false);
    assert_eq!(
        &section(&asm, ".eh_frame")[42..52],
        unhex("80808080808080808002")
    );
}

#[cfg(feature = "riscv")]
#[test]
fn cfi_escape_preserves_relaxable_riscv_uleb128_distance() {
    let src = ".cfi_startproc\nbegin:\n.cfi_escape 0x2e,uleb128(end-begin)\n\
               call helper\nend:\nret\n.cfi_endproc\n";
    let asm = assemble_with("riscv64", src, false);
    // The linker's relaxation can replace the eight-byte call with a JAL.
    assert_eq!(&section(&asm, ".eh_frame")[37..39], &[0x2e, 8]);
    assert!(relocs_in(&asm, ".eh_frame").ends_with(&[(38, 60), (38, 61)]));
    let signed = src.replace("uleb128", "sleb128");
    assert!(errors_for("riscv64", &signed).contains("no relocation"));
}

#[cfg(feature = "x86")]
#[test]
fn cfi_escape_address_uses_abi_size_and_rejects_oversized_fields() {
    let src = ".cfi_startproc\nnop\n.cfi_escape 0x2e,1,addr(address),data4(value),data2(0x7654)\n.cfi_endproc\n";
    for (arch, reloc) in [("i386", 1), ("x32", 10)] {
        let asm = assemble_with(arch, src, false);
        assert_eq!(
            relocs_in(&asm, ".eh_frame"),
            [(32, 2), (44, reloc), (48, reloc)]
        );
        assert_eq!(&section(&asm, ".eh_frame")[52..54], &[0x54, 0x76]);
        assert!(
            errors_for(arch, &src.replace("addr(address)", "data8(address)"))
                .contains("address size")
        );
    }
}

#[cfg(feature = "x86")]
#[test]
fn cfi_register_expressions_and_position_dependent_addresses() {
    let corpus = include_str!("../tools/dwarf-diff/x86-64.txt");
    let source = corpus_case(corpus, "register expressions and local encoded addresses");
    let asm = assemble_with("x86-64", source, false);
    // FRAME_REG+2 is 7. Bare rbp names register 6 even though a symbol
    // of the same name was assigned 3.
    assert_eq!(
        &section(&asm, ".eh_frame")[30..40],
        &[0x0c, 7, 16, 9, 3, 5, 0x86, 2, 8, 1]
    );
    let refs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    assert_eq!(refs, [(19, 2, 4), (48, 2, 0), (57, 2, 1), (67, 2, 1)]);

    let source = corpus_case(corpus, "absolute personality and LSDA operands");
    let asm = assemble_with("x86-64", source, false);
    let bytes = section(&asm, ".eh_frame");
    assert_eq!(&bytes[19..23], &1u32.to_le_bytes());
    assert_eq!(&bytes[49..57], &42u64.to_le_bytes());
}

#[cfg(feature = "x86")]
#[test]
fn cfi_labels_point_into_the_frame_and_encoded_values_relocate() {
    let source = corpus_case(
        include_str!("../tools/dwarf-diff/x86-64.txt"),
        "labels and encoded register values",
    );
    let asm = assemble_with("x86-64", source, false);
    let eh = section(&asm, ".eh_frame");
    assert_eq!(&eh[41..49], &[0x0e, 24, 0x41, 0x16, 3, 6, 0xf1, 0x1b]);
    assert_eq!(&eh[53..57], &[0x16, 12, 9, 3]); // DW_OP_addr
    assert_eq!(&eh[65..70], &[0x16, 32, 6, 0xf1, 0x83]);
    assert_eq!(
        relocs_in(&asm, ".eh_frame"),
        [(32, 2), (49, 2), (57, 1), (70, 10)]
    );
    for (name, expected) in [("first_rule", 41), ("next_rule", 44)] {
        let (id, _) = asm
            .symbols
            .iter()
            .find(|(_, sym)| asm.interner.get(sym.name) == name)
            .unwrap();
        let (sec, offset) = asm.symbol_target_section(id).unwrap();
        assert_eq!(asm.interner.get(asm.section(sec).name), ".eh_frame");
        assert_eq!(offset, expected);
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn cfi_address_spaces_and_aarch64_cie_augmentations_match_llvm() {
    let source = corpus_case(
        include_str!("../tools/dwarf-diff/aarch64.txt"),
        "address spaces, signed return addresses and tagged frames",
    );
    let asm = assemble_with("aarch64", source, false);
    let eh = section(&asm, ".eh_frame");
    assert_eq!(&eh[9..13], b"zRG\0");
    assert_eq!(&eh[53..57], b"zRB\0");
    assert_eq!(&eh[97..103], b"zRSBG\0");
    // DW_CFA_AARCH64_negate_ra_state_with_pc, DW_CFA_LLVM_def_aspace_cfa
    // with address space 128, and two rules relative to that new CFA.
    assert_eq!(
        &eh[130..140],
        &[0x2c, 0x30, 3, 16, 0x80, 1, 0x0e, 24, 0x85, 6]
    );
}

#[cfg(feature = "x86")]
#[test]
fn gnu_frame_sections_accumulate_at_each_procedure_start() {
    let asm = assemble_with(
        "x86-64",
        ".cfi_startproc\nnop\n.cfi_sections .debug_frame\n.cfi_endproc\n\
         .cfi_startproc\nnop\nnop\n.cfi_endproc\n\
         .cfi_sections\n.cfi_startproc\nnop\n.cfi_endproc\n",
        false,
    );
    // All three continue to have unwind data. The debugger gets only the
    // two procedures started after .debug_frame was requested.
    assert_eq!(relocs_in(&asm, ".eh_frame"), [(32, 2), (52, 2), (72, 2)]);
    assert_eq!(
        relocs_in(&asm, ".debug_frame"),
        [(28, 10), (32, 1), (52, 10), (56, 1)]
    );
    let starts: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| r.kind == 1)
        .map(|r| r.addend)
        .collect();
    assert_eq!(starts, [1, 3]);
    for first in [".debug_frame", ""] {
        let src = format!(
            ".cfi_sections {first}\n.cfi_startproc\nnop\n.cfi_endproc\n.cfi_sections .eh_frame\n"
        );
        assert!(errors(&src).contains("inconsistent uses of .cfi_sections"));
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_frame_sections_use_the_last_selection_for_every_procedure() {
    let asm = assemble_with(
        "aarch64",
        ".cfi_startproc\nnop\n.cfi_endproc\n\
         .cfi_sections .debug_frame\n.cfi_startproc\nnop\n.cfi_endproc\n",
        false,
    );
    assert!(relocs_in(&asm, ".eh_frame").is_empty());
    assert_eq!(relocs_in(&asm, ".debug_frame").len(), 4);
}

#[cfg(feature = "x86")]
#[test]
fn interleaved_cfi_frames_resume_in_their_original_subsection() {
    let asm = assemble_with(
        "x86-64",
        ".text 2\nnop\n.cfi_startproc\nnop\n\
         .text 0\n.cfi_startproc\nnop\n\
         .pushsection .text.nested,\"ax\"\n.cfi_startproc\nnop\nnop\nnop\n.cfi_endproc\n\
         .popsection\nnop\n.cfi_endproc\n.text 2\n.cfi_endproc\n",
        false,
    );
    // GNU as writes frames in the order they started, even though
    // subsection 2 now follows subsection 0 in .text.
    let frame = section(&asm, ".eh_frame");
    assert_eq!([frame[0x24], frame[0x38], frame[0x4c]], [1, 2, 3]);
    let relocations: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| {
            let (sec, _) = asm.symbol_target_section(r.symbol.unwrap()).unwrap();
            (r.offset, asm.interner.get(asm.section(sec).name), r.addend)
        })
        .collect();
    assert_eq!(
        relocations,
        [
            (0x20, ".text", 3),
            (0x34, ".text", 0),
            (0x48, ".text.nested", 0)
        ]
    );
}

#[cfg(feature = "x86")]
#[test]
fn a_frame_cannot_finish_in_a_different_subsection() {
    // Subsection 0 would put the end before the start after ordering.
    let src = ".text 2\nnop\n.cfi_startproc\nnop\n.text 0\n.cfi_endproc";
    assert!(errors(src).contains("same section and subsection"));
    let src = ".text 2\n.cfi_startproc\n.text 0\n.cfi_startproc\nnop";
    assert_eq!(errors(src).matches("missing .cfi_endproc").count(), 2);
    assert!(errors(".cfi_sections .eh_frame,").contains("expected a section name"));
    assert!(errors(".struct 4\n.cfi_startproc").contains("code addresses"));
}

#[cfg(feature = "x86")]
#[test]
fn cfi_rejects_bad_encodings_labels_offsets_and_sections() {
    for (directive, reason) in [
        (".cfi_label same\n.cfi_label same", "already defined"),
        (".cfi_escape 256", "does not fit"),
        (".cfi_escape data2(65536)", "does not fit"),
        (".cfi_escape data1(1)", "unknown .cfi_escape field"),
        (".cfi_escape uleb128(missing)", "must be an absolute value"),
        (".cfi_escape sleb128(x@GOTPCREL)", "relocation modifier"),
        (".cfi_escape uleb128()", "expected an expression"),
        (".cfi_escape sleb128(1", "expected `)`"),
        (".cfi_b_key_frame", "requires AArch64"),
        (".cfi_val_encoded_addr 1, 0xff, sym", "encoding"),
        (".cfi_val_encoded_addr 1, 1, sym", "encoding"),
        (".cfi_val_encoded_addr 1, 0x1b, 8", "invalid address"),
        (".cfi_val_encoded_addr 1, 0, a-b", "invalid address"),
        (".cfi_lsda 0x1b, 42", "invalid address"),
        (".cfi_lsda 0, a-b", "invalid address"),
        (".set abs, 8\n.cfi_personality 0x9b, abs", "invalid address"),
        (".cfi_personality 0, a-b", "invalid address"),
        (".cfi_offset 2147483648,-8", "bad register expression"),
        (
            ".set REG, -1\n.cfi_offset REG,-8",
            "bad register expression",
        ),
        (".cfi_restore_state", "previous remember"),
        (".cfi_offset %rbx,-3", "multiple of 8"),
        (".cfi_rel_offset %rbx,3", "multiple of 8"),
        (".cfi_def_cfa_offset -3", "multiple of 8"),
        (".cfi_def_cfa 7,-7", "multiple of 8"),
        (".cfi_adjust_cfa_offset -9", "multiple of 8"),
        (".cfi_adjust_cfa_offset 9223372036854775807", "overflow"),
        (".cfi_rel_offset %rbx,-9223372036854775808", "overflow"),
        (".data", "same section"),
    ] {
        let src = format!("nop\n.cfi_startproc\n{directive}\n.cfi_endproc\n");
        let e = errors_for("x86-64", &src);
        assert!(e.contains(reason), "{src}\n{e}");
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn llvm_frames_reject_state_underflow_and_inexact_save_offsets() {
    for rule in [
        ".cfi_offset x19,-3",
        ".cfi_val_offset x19,5",
        ".cfi_def_cfa_offset 12\n.cfi_rel_offset x19,3",
    ] {
        let src = format!(".cfi_startproc\n{rule}\nnop\n.cfi_endproc");
        assert!(
            errors_for("aarch64", &src).contains("multiple of 4"),
            "{rule}"
        );
    }
    let src = ".cfi_startproc\n.cfi_remember_state\n\
        .text 1\n.cfi_startproc\n.cfi_restore_state\nnop\n.cfi_endproc\n\
        .text 0\n.cfi_restore_state\nnop\n.cfi_endproc\n";
    assert_eq!(
        errors_for("aarch64", src)
            .matches("previous remember")
            .count(),
        1
    );
}

#[cfg(feature = "aarch64")]
#[test]
fn a_simple_procedure_never_inherits_the_previous_frame_rules() {
    let src = ".cfi_sections .eh_frame,.debug_frame\n\
        .cfi_startproc\nnop\n.cfi_def_cfa_offset 32\n.cfi_endproc\n\
        .cfi_startproc simple\nnop\n.cfi_adjust_cfa_offset 8\n.cfi_endproc\n";
    let asm = assemble_with("aarch64", src, false);
    for section_name in [".eh_frame", ".debug_frame"] {
        let bytes = section(&asm, section_name);
        assert!(bytes.windows(2).any(|w| w == [0x0e, 8]));
        assert!(!bytes.windows(2).any(|w| w == [0x0e, 40]));
    }
    // The simple procedure points to a CIE without target initial rules.
    let cie_offsets: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| {
            asm.interner.get(asm.section(r.section).name) == ".debug_frame" && r.kind == 258
        })
        .map(|r| r.addend)
        .collect();
    assert_eq!(cie_offsets, [0, 0x38]);
}

#[cfg(feature = "mips")]
fn compact_example(arch: &str, title: &str) -> Assembler {
    let src = include_str!("../tools/dwarf-diff/compact.txt")
        .split("=== ")
        .filter_map(|s| s.split_once('\n'))
        .find(|(s, _)| s.starts_with(title))
        .unwrap()
        .1;
    assemble_with(arch, src, false)
}

#[cfg(feature = "mips")]
#[test]
fn mips_compact_entries_distinguish_inline_extended_and_dwarf_forms() {
    for arch in ["mips", "mipsel", "mips64", "mips64el"] {
        let asm = compact_example(arch, "inline program");
        let entries = section(&asm, ".eh_frame_entry");
        assert_eq!(entries.len(), 24);
        let word = |i| {
            let b = entries[i..i + 4].try_into().unwrap();
            if arch.ends_with("el") {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        };
        // The first low bit selects an out-of-line reference. The second
        // one selects .eh_frame rather than .gnu_extab.
        assert_eq!(word(0), 0);
        assert_eq!(&entries[4..8], &[1, 1, 2, 0x5c]);
        assert_eq!((word(8), word(12)), (5, 0));
        assert_eq!((word(16), word(20)), (9, 21));
        assert_eq!(
            relocs_in(&asm, ".eh_frame_entry"),
            [(0, 248), (8, 248), (12, 248), (16, 248), (20, 248)]
        );
        assert_eq!(section(&asm, ".gnu_extab"), [3, 1, 2, 3, 4, 5, 0x5f, 0x5c]);
        assert_eq!(relocs_in(&asm, ".eh_frame"), [(28, 248)]);
    }
}

#[cfg(feature = "mips")]
#[test]
fn mips_compact_entries_continue_when_debug_frames_start() {
    let asm = compact_example("mips", "start debug frames");
    assert_eq!(
        relocs_in(&asm, ".eh_frame_entry"),
        [(0, 248), (8, 248), (16, 248)]
    );
    assert_eq!(
        relocs_in(&asm, ".debug_frame"),
        [(20, 2), (24, 2), (36, 2), (40, 2)]
    );
}

#[cfg(feature = "mips")]
#[test]
fn mips_compact_lsda_follows_the_padded_program() {
    let asm = compact_example("mips", "inline LSDA");
    assert_eq!(
        section(&asm, ".gnu_extab"),
        [
            1, 1, 0x5f, 0x5c, 7, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0x5f, 0x5c, 9
        ]
    );
    assert_eq!(relocs_in(&asm, ".gnu_extab"), [(9, 248)]);
    assert_eq!(
        section(&asm, ".eh_frame_entry"),
        unhex("00000001000000000000000500000008")
    );

    let asm = compact_example("mips", "compact frame with");
    assert_eq!(section(&asm, ".eh_frame_entry"), unhex("00000000015c5c5c"));
    assert_eq!(
        section(&asm, ".debug_frame"),
        unhex("00000010ffffffff0100017c1f0d1d0e1000000000000010000000000000000000000008449f0200")
    );
}

#[cfg(feature = "mips")]
#[test]
fn compact_directives_check_the_selected_format_and_frame() {
    for (src, want) in [
        (
            ".cfi_startproc\n.cfi_fde_data 1\n.cfi_endproc",
            "requires MIPS",
        ),
        (
            ".cfi_sections .eh_frame_entry\n.cfi_inline_lsda",
            "completed frame",
        ),
        (
            ".cfi_sections .eh_frame_entry\n.cfi_startproc\n.cfi_endproc\n.cfi_inline_lsda",
            "preceding",
        ),
        (
            ".cfi_sections .eh_frame_entry\n.cfi_startproc\n.cfi_fde_data 256\n.cfi_endproc",
            "fit in a byte",
        ),
        (
            ".cfi_sections .eh_frame_entry\n.cfi_startproc\n.cfi_personality_id 4\n.cfi_endproc",
            "personality id",
        ),
        (
            ".cfi_sections .eh_frame_entry\n.cfi_startproc\n.cfi_personality 0x9b,s\n.cfi_endproc",
            "encoding",
        ),
        (
            ".cfi_startproc\n.cfi_sections .eh_frame_entry\n.cfi_endproc",
            "change compact",
        ),
    ] {
        let msg = errors_for("mips", &format!("{src}\n"));
        assert!(msg.contains(want), "{src}\n{msg}");
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn dwarf64_widens_debug_frame_only() {
    let src = ".cfi_sections .eh_frame,.debug_frame\n.text\nf:\n\
               .cfi_startproc\nnop\nnop\n.cfi_endproc\n";
    let default = assemble_with("aarch64", src, false);
    let mut asm = Assembler::new(
        rsasm::arch::lookup("aarch64").unwrap(),
        Options::new().with_dwarf64(true),
    );
    asm.assemble_str("test.s", src);
    assert!(asm.finish());
    assert_eq!(
        section(&asm, ".debug_frame"),
        unhex(
            "ffffffff1400000000000000ffffffffffffffff04000800017c1e0c1f000000\
             ffffffff1c0000000000000000000000000000000000000000000000080000000000000000000000"
        )
    );
    assert_eq!(relocs_in(&asm, ".debug_frame"), [(0x2c, 257), (0x34, 257)]);
    assert_eq!(section(&asm, ".eh_frame"), section(&default, ".eh_frame"));
    assert_eq!(
        relocs_in(&asm, ".eh_frame"),
        relocs_in(&default, ".eh_frame")
    );
}

#[cfg(feature = "x86")]
#[test]
fn explicit_cie_versions_apply_to_both_frame_sections() {
    let src = ".text\n.cfi_sections .eh_frame,.debug_frame\n.cfi_startproc\n\
               .cfi_return_column 128\nnop\n.cfi_endproc\n";
    // GNU as 2.47 on x86-64. Column 128 is one byte in CIE version 1
    // and a two-byte ULEB128 in the later versions.
    for (version, eh, debug) in [
        (1, "017a5200017880011b", "01000178800c"),
        (3, "037a520001788001011b", "0300017880010c"),
        (4, "047a5200080001788001011b", "04000800017880010c"),
    ] {
        let options = Options::new().with_dwarf_cie_version(version);
        assert_eq!(options.dwarf_cie_version(), Some(version));
        let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
        asm.assemble_str("test.s", src);
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        assert!(section(&asm, ".eh_frame")[8..].starts_with(&unhex(eh)));
        assert!(section(&asm, ".debug_frame")[8..].starts_with(&unhex(debug)));
        assert!(
            !asm.sections
                .iter()
                .any(|s| asm.interner.get(s.name) == ".debug_line")
        );
    }
    for arch in ["i386", "x32"] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup(arch).unwrap(),
            Options::new().with_dwarf_cie_version(4),
        );
        asm.assemble_str("test.s", src);
        assert!(asm.finish());
        assert_eq!(&section(&asm, ".eh_frame")[12..14], &[4, 0]);
        assert_eq!(&section(&asm, ".debug_frame")[10..12], &[4, 0]);
    }
}

#[cfg(feature = "x86")]
#[test]
fn cie_rejects_invalid_versions_and_wide_return_columns_in_version_one() {
    let src = ".cfi_startproc\n.cfi_return_column 300\nnop\n.cfi_endproc";
    assert!(errors(src).contains("return column 300 overflows CIE version 1"));
    for version in [0, 1, 2, 3, 4, 5] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            Options::new().with_dwarf_cie_version(version),
        );
        asm.assemble_str("test.s", src);
        if matches!(version, 3 | 4) {
            assert!(asm.finish());
            let at = if version == 3 { 14 } else { 16 };
            assert_eq!(&section(&asm, ".eh_frame")[at..at + 2], &[0xac, 2]);
        } else {
            assert!(!asm.finish());
            assert!(asm.diags.render(&asm.sm, false).contains("CIE version"));
        }
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn debug_frame_distinguishes_return_columns() {
    let mut asm = Assembler::new(
        rsasm::arch::lookup("aarch64").unwrap(),
        Options::new().with_dwarf_cie_version(3),
    );
    asm.assemble_str(
        "test.s",
        ".cfi_sections .debug_frame\n\
        .cfi_startproc\n.cfi_return_column 12\nnop\n.cfi_endproc\n\
        .cfi_startproc\n.cfi_return_column 13\nnop\n.cfi_endproc\n",
    );
    assert!(asm.finish());
    let debug = section(&asm, ".debug_frame");
    for column in [12, 13] {
        assert!(debug.windows(5).any(|s| s == [3, 0, 1, 0x7c, column]));
    }
}

#[cfg(feature = "x86")]
#[test]
fn split_line_table_shares_a_header_and_tracks_comdat_membership() {
    let src = format!(
        "{LINES}.section .text.foo,\"axG\",@progbits,foo,comdat\n\
        .globl foo\nfoo:\n.loc 1 41 0\nnop\n\
        .section .text.bar,\"ax\"\n.loc 1 52 0\nret\n"
    );
    for (wide, at, kind, width) in [(false, 0, 2, 4), (true, 4, 24, 8)] {
        let build = |split| {
            let options = Options::new().with_dwarf64(wide).with_dwarf_sections(split);
            assert_eq!(options.dwarf_sections(), split);
            let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
            asm.assemble_str("test.s", &src);
            assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
            asm
        };
        let asm = build(true);
        let find = |name| {
            asm.sections
                .iter()
                .find(|s| asm.interner.get(s.name) == name)
                .unwrap()
        };
        assert_eq!(find(".debug_line_end").size, 0);
        assert!(find(".debug_line.text.foo").flags.group);
        assert_eq!(find(".debug_line.text.foo").group, find(".text.foo").group);
        assert!(!find(".debug_line.text.bar").flags.group);
        let length = asm
            .relocs
            .iter()
            .find(|r| r.section == find(".debug_line").id)
            .unwrap();
        assert_eq!(
            (length.offset, length.kind, length.addend),
            (at, kind, -width)
        );
        assert_eq!(length.symbol, find(".debug_line_end").sym);
        let mut joined = section(&asm, ".debug_line");
        for name in [".debug_line.text.foo", ".debug_line.text.bar"] {
            assert_eq!(relocs_in(&asm, name), [(3, 1)]);
            joined.extend(section(&asm, name));
        }
        let after_length = at as usize + width as usize;
        let ordinary = section(&build(false), ".debug_line");
        assert_eq!(joined[after_length..], ordinary[after_length..]);
        rsasm::output::elf::build(&asm).unwrap();
    }
}

#[cfg(feature = "riscv")]
#[test]
fn split_line_table_uses_riscv_difference_relocations() {
    let mut asm = Assembler::new(
        rsasm::arch::lookup("riscv64").unwrap(),
        Options::new().with_dwarf_sections(true),
    );
    asm.assemble_str(
        "test.s",
        ".section .text.foo,\"ax\"\n.file 1 \"a.c\"\n.loc 1 1\nnop\n",
    );
    assert!(asm.finish());
    assert_eq!(relocs_in(&asm, ".debug_line"), [(0, 35), (0, 39)]);
    assert!(relocs_in(&asm, ".debug_line.text.foo").contains(&(3, 2)));
}

#[cfg(feature = "x86")]
#[test]
fn i386_dwarf_line_rel_fields_include_the_existing_string_pool() {
    // GCC supplies the first 0x17 bytes of .debug_line_str. In an ELF
    // REL object each field must hold the full offset from the section
    // symbol, including those bytes, before the linker merges strings.
    let asm = assemble_with(
        "i386",
        ".file 0 \"/build\" \"/src/compiler.c\"\n.file 1 \"/src/compiler.c\"\n\
         .loc 1 4 26\nnop\n.section .debug_line_str,\"MS\",@progbits,1\n\
         .string \"/src/compiler.c\"\n.string \"/build\"\n",
        false,
    );
    let pool = asm
        .sections
        .iter()
        .find(|s| asm.interner.get(s.name) == ".debug_line_str")
        .unwrap();
    let line = section(&asm, ".debug_line");
    let offsets: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| {
            asm.interner.get(asm.section(r.section).name) == ".debug_line" && r.symbol == pool.sym
        })
        .map(|r| {
            assert_eq!(r.kind, 1); // R_386_32
            let i = r.offset as usize;
            u32::from_le_bytes(line[i..i + 4].try_into().unwrap())
        })
        .collect();
    assert_eq!(offsets, [0x17, 0x1e, 0x23, 0x2e]);
}

#[cfg(feature = "x86")]
#[test]
fn dwarf_string_offsets_select_entries_before_the_linker_merges_pools() {
    for wide in [false, true] {
        let options = Options::new().with_dwarf64(wide).with_debug_names(true);
        let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
        asm.assemble_str(
            "second.s",
            ".section .debug_str,\"MS\",@progbits,1\n.asciz \"first\"\n\
            .text\nsecond:\nnop\nthird:\nret\n",
        );
        assert!(asm.finish());
        for (from, to) in [
            (".debug_info", ".debug_str"),
            (".debug_line", ".debug_line_str"),
            (".debug_names", ".debug_str"),
        ] {
            let pool = asm
                .sections
                .iter()
                .find(|s| asm.interner.get(s.name) == to)
                .unwrap();
            let mut offsets = vec![];
            for r in &asm.relocs {
                let Some(id) = r.symbol else { continue };
                if asm.interner.get(asm.section(r.section).name) == from
                    && asm
                        .symbol_target_section(id)
                        .is_some_and(|(s, _)| s == pool.id)
                {
                    assert_eq!(pool.sym, Some(id), "{from} to {to}");
                    offsets.push(r.addend);
                }
            }
            assert!(
                offsets.iter().any(|&n| n > 0),
                "{from} to {to}: {offsets:?}"
            );
            if to == ".debug_str" {
                assert!(offsets.iter().all(|&n| n >= 6), "{offsets:?}");
            }
        }
    }
}

#[cfg(feature = "x86")]
#[test]
fn dwarf64_ranges_offsets_and_forms() {
    let src = format!("{LINES}.section .text.other,\"ax\"\n.loc 1 8 0\nnop\n");
    for version in 3..=5 {
        let options = Options::new()
            .with_dwarf64(true)
            .with_dwarf_version(version);
        let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
        asm.assemble_str("test.s", &src);
        assert!(asm.finish());
        for name in [".debug_info", ".debug_line", ".debug_aranges"] {
            let data = section(&asm, name);
            assert_eq!(&data[..4], &[0xff; 4]);
            assert_eq!(
                u64::from_le_bytes(data[4..12].try_into().unwrap()),
                data.len() as u64 - 12
            );
            assert!(relocs_in(&asm, name).iter().all(|&(_, kind)| kind == 1));
        }
        let form = if version == 3 { 7 } else { 0x17 };
        assert_eq!(
            &section(&asm, ".debug_abbrev")[3..7],
            &[0x10, form, 0x55, form]
        );
        if version == 5 {
            let ranges = section(&asm, ".debug_rnglists");
            assert_eq!(&ranges[..4], &[0xff; 4]);
            assert_eq!(ranges[20], 7); // DW_RLE_start_length
            let offset = asm
                .relocs
                .iter()
                .find(|r| {
                    asm.interner.get(asm.section(r.section).name) == ".debug_info"
                        && r.offset == 0x21
                })
                .unwrap();
            assert_eq!(offset.addend, 20);
        }
    }
}

#[cfg(feature = "x86")]
#[test]
fn dwarf64_requires_supported_arch_format_and_version() {
    use rsasm::output::Format;
    for (arch, opts) in [
        ("i386", Options::new()),
        ("x86-64", Options::new().with_format(Format::Coff)),
        ("x86-64", Options::new().with_dwarf_version(2)),
    ] {
        let mut asm = Assembler::new(rsasm::arch::lookup(arch).unwrap(), opts.with_dwarf64(true));
        asm.assemble_str("test.s", "nop\n");
        assert!(!asm.finish());
        assert!(asm.diags.render(&asm.sm, false).contains("DWARF64"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn dwarf_name_index_points_to_the_final_label_and_subprogram_dies() {
    // The two spellings share a hash but have different DIEs and strings.
    let src = ".text\n.type Abc,@function\nAbc:\nnop\nabc:\nnop\n\
               .Lprivate: nop\n.size Abc,.-Abc\n";
    for wide in [false, true] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            Options::new().with_debug_names(true).with_dwarf64(wide),
        );
        asm.assemble_str("test.s", src);
        assert!(asm.finish());
        let info = section(&asm, ".debug_info");
        let names = section(&asm, ".debug_names");
        let width = if wide { 8 } else { 4 };
        let start = if wide { 12 } else { 4 };
        let field = |at, n| {
            let mut bytes = [0u8; 8];
            bytes[..n].copy_from_slice(&names[at..at + n]);
            u64::from_le_bytes(bytes) as usize
        };
        assert_eq!(field(start, 2), 5);
        assert_eq!(field(start + 4, 4), 1);
        assert_eq!(field(start + 16, 4), 2);
        assert_eq!(field(start + 20, 4), 2);
        let abbrev_size = field(start + 24, 4);
        let hashes = start + 32 + width + 8;
        assert_eq!(field(hashes, 4), 0x0b88_5c8b);
        assert_eq!(field(hashes + 4, 4), 0x0b88_5c8b);
        let offsets = hashes + 8 + width * 2;
        let pool = offsets + width * 2 + abbrev_size;
        for (i, code) in [2, 4].into_iter().enumerate() {
            let entry = pool + field(offsets + width * i, width);
            let die = field(entry + 1, width);
            assert_eq!(info[die], code);
        }
        assert_eq!(relocs_in(&asm, ".debug_names").len(), 3);
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn dwarf_name_index_groups_repeated_label_names() {
    let mut asm = Assembler::new(
        rsasm::arch::lookup("aarch64").unwrap(),
        Options::new().with_debug_names(true),
    );
    // The LLVM label DIEs drop the leading underscore.
    asm.assemble_str("test.s", "_abc: nop\nabc: nop\n");
    assert!(asm.finish());
    let names = section(&asm, ".debug_names");
    assert_eq!(names[24], 1); // name_count
    let pool = 56 + names[28] as usize;
    assert_eq!(names[pool], 1);
    assert_eq!(names[pool + 5], 1);
    assert_eq!(names[pool + 10], 0);
    assert_eq!(relocs_in(&asm, ".debug_names").len(), 2);
}

#[cfg(feature = "x86")]
#[test]
fn dwarf_macros_follow_definition_and_purge_order() {
    for wide in [false, true] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            Options::new().with_debug_macro(true).with_dwarf64(wide),
        );
        asm.assemble_str(
            "main.s",
            ".macro Foo x\n.byte \\x\n.endm\nFoo 3\n.purgem foo\nnop\n",
        );
        asm.assemble_str("other.s", ".macro Foo\nnop\n.endm\nFoo\n");
        assert!(asm.finish());
        let data = section(&asm, ".debug_macro");
        let start = if wide { 11 } else { 7 };
        let flags = if wide { 3 } else { 2 };
        assert_eq!(&data[..3], &[5, 0, flags]);
        assert_eq!(
            &data[start..],
            b"\x03\0\0\x01\x01Foo(x) .byte \\x\0\x02\x05Foo\0\x03\0\x02\x01\x01Foo nop\0\x04\x04\0"
        );
        assert_eq!(
            relocs_in(&asm, ".debug_macro"),
            [(3, if wide { 1 } else { 10 })]
        );
        assert!(
            section(&asm, ".debug_abbrev")
                .windows(2)
                .any(|w| w == [0x79, 0x17])
        );
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn dwarf_macro_includes_get_file_numbers_without_instructions() {
    let dir = std::env::temp_dir().join(format!("rsasm-dwarf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("decls.inc"), ".macro Double\nnop\nnop\n.endm\n").unwrap();
    let opts = Options::new()
        .with_debug_macro(true)
        .with_include_path(dir.clone());
    let mut asm = Assembler::new(rsasm::arch::lookup("aarch64").unwrap(), opts);
    asm.assemble_str("main.s", ".include \"decls.inc\"\nDouble\n");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(asm.finish());
    let data = section(&asm, ".debug_macro");
    assert_eq!(
        &data[7..],
        b"\x03\0\0\x03\x01\x01\x01\x01Double nop\nnop\0\x04\x04\0"
    );
    let line = section(&asm, ".debug_line_str");
    assert!(line.windows(10).any(|w| w == b"decls.inc\0"));
    let info = section(&asm, ".debug_info");
    assert!(info.windows(7).any(|w| w == b"main.s\0"));
}

#[cfg(feature = "x86")]
#[test]
fn dwarf5_indexes_and_macros_require_version_5() {
    for opts in [
        Options::new().with_debug_macro(true),
        Options::new().with_debug_names(true),
    ] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            opts.with_dwarf_version(4),
        );
        asm.assemble_str("test.s", "nop\n");
        assert!(!asm.finish());
        assert!(
            asm.diags
                .render(&asm.sm, false)
                .contains("require DWARF version 5")
        );
    }
}
