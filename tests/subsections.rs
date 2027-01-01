//! GNU subsections are ordered before relaxation and disappear in the object.

mod common;
#[allow(unused_imports)]
use common::*;

#[cfg(feature = "x86")]
#[test]
fn switches_keep_the_current_and_previous_subsection() {
    assert_eq!(
        text(".text 2\n.byte 2\n.subsection 1\n.byte 1\n.previous\n.byte 3\n.text\n.byte 0"),
        [0, 1, 2, 3],
    );
    let source = r#"
        .set n, 1
        .text n+1
        .byte 4
        .text 1
        .byte 2
        .pushsection .text, 0, "ax", @progbits
        .byte 0
        .pushsection .data, 3
        .byte 8
        .popsection
        .byte 1
        .popsection
        .lcomm scratch, 1
        .byte 3
        .previous
        .byte 5
        .data 1
        .byte 7
        .data
        .byte 6
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [0, 1, 2, 3, 4, 5]);
    assert_eq!(section(&asm, ".data"), [6, 7, 8]);
    assert_eq!(text(".text 8192\n.byte 1\n.text\n.byte 0"), [0, 1]);
    assert!(errors(".text 8193").contains("8192"));
    assert!(errors(".subsection -1").contains("subsection"));
    assert!(errors(".subsection unknown").contains("absolute"));
}

#[cfg(feature = "x86")]
#[test]
fn labels_at_boundaries_and_empty_streams_stay_distinct() {
    assert_eq!(
        text(
            ".text 2\na: .byte 20\nb:\n.text 1\nc: .byte 10\n.text\nd: .byte 1,b-d,a-d,c-d\n.text 2\n.byte 21"
        ),
        [1, 6, 5, 4, 10, 20, 21],
    );
    assert_eq!(
        text(".text 3\nend:\n.text 2\n.byte 1\n.text 1\nempty:\n.text 0\nx: .byte empty-x,end-x"),
        [2, 3, 1]
    );
    assert_eq!(
        text(".bss 2\na: .zero 7\n.bss 0\nb: .zero 3\n.bss 1\n.zero 2\n.text\n.long a-b"),
        5u32.to_le_bytes()
    );
}

#[cfg(feature = "x86")]
#[test]
fn relaxation_alignment_and_external_relocations_see_final_order() {
    // A numeric forward reference in source is a backward jump in the object.
    assert_eq!(text(".text 1\njmp 1f\n.text 0\n1: nop"), [0x90, 0xeb, 0xfd]);
    let source = ".text 1\n.p2align 3,0\ntarget: .long ext\n.text\n jmp target\n.space 130";
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(&section(&asm, ".text")[..5], [0xe9, 131, 0, 0, 0]);
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(asm.relocs[0].offset, 136);
}

#[cfg(feature = "x86")]
#[test]
fn line_rows_and_frame_addresses_follow_their_instructions() {
    let head = ".file 1 \"a.c\"\n";
    let tail = ".cfi_startproc\n.loc 1 2\nnop\n.cfi_def_cfa_offset 16\nret\n.cfi_endproc\n";
    let first = ".loc 1 1\nmovl $42,%eax\n";
    let ordered = assemble(&format!("{head}{first}{tail}"));
    let switched = assemble(&format!("{head}.text 1\n{tail}.text\n{first}"));
    for asm in [&ordered, &switched] {
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
    }
    for name in [".text", ".debug_line", ".eh_frame"] {
        assert_eq!(section(&ordered, name), section(&switched, name), "{name}");
    }
    let relocations = |asm: &rsasm::assembler::Assembler| {
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.addend))
            .collect::<Vec<_>>()
    };
    assert_eq!(relocations(&ordered), relocations(&switched));
}

#[cfg(feature = "arm")]
#[test]
fn literal_pools_are_local_to_each_subsection() {
    let a = "ldr r0, =0x11223344\n";
    let b = "ldr r1, =0x11223344\n";
    let ordered = text_for("arm", &format!("{a}.ltorg\n{b}.ltorg"));
    assert_eq!(ordered.len(), 16);
    assert_eq!(text_for("arm", &format!(".text 2\n{b}.text\n{a}")), ordered);
    assert_eq!(
        text_for("arm", &format!(".text 2\n{b}.text\n{a}.ltorg")),
        ordered
    );
}

#[cfg(feature = "arm")]
#[test]
fn mapping_ranges_follow_the_emitted_bytes_across_streams() {
    fn mapping(source: &str) -> Vec<(u64, &'static str)> {
        let asm = assemble_for("arm", source);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        asm.mapping_symbols
            .iter()
            .filter(|m| m.section.0 == 0)
            .map(|m| (m.offset, m.name))
            .collect()
    }
    for source in [
        "nop\n.text 1",
        ".text 1\nnop\n.text 0\nnop",
        "nop\n.text 1\nnop\n.text 0\nnop",
    ] {
        assert_eq!(mapping(source), [(0, "$a")], "{source}");
    }
    for source in ["nop\n.text 1\n.word 0", ".text 1\n.word 0\n.text 0\nnop"] {
        assert_eq!(mapping(source), [(0, "$a"), (4, "$d")], "{source}");
    }
    assert_eq!(mapping(".text 1\n.word 0\n.text 0\n.word 1"), [(0, "$d")]);
    assert_eq!(
        mapping(".text 1\nnop\n.text 0\n.word 1"),
        [(0, "$d"), (4, "$a")]
    );
    let mixed = ".text 2\n.thumb\nbx lr\n.text 1\n.word 0\n.text\n.arm\nnop";
    assert_eq!(mapping(mixed), [(0, "$a"), (4, "$d"), (8, "$t")]);
    assert_eq!(&text_for("arm", mixed)[8..], [0x70, 0x47, 0x00, 0xbf]);
}

#[cfg(feature = "aarch64")]
#[test]
fn a64_data_between_code_streams_has_its_own_range() {
    let asm = assemble_for("aarch64", ".text 2\nret\n.text 1\n.word 42\n.text\nnop");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let ranges: Vec<_> = asm
        .mapping_symbols
        .iter()
        .map(|m| (m.offset, m.name))
        .collect();
    assert_eq!(ranges, [(0, "$x"), (4, "$d"), (8, "$x")]);
}

// AAELF32 and AAELF64 require full coverage, even if the first explicit
// data event (.space here) follows some ordinary unmarked bytes.
#[test]
#[cfg(any(feature = "arm", feature = "aarch64"))]
fn mixed_sections_are_mapped_all_the_way_back_to_zero() {
    for (target, code) in [
        #[cfg(feature = "arm")]
        ("arm", "$a"),
        #[cfg(feature = "aarch64")]
        ("aarch64", "$x"),
    ] {
        let a = assemble_for(target, ".byte 1\n.space 3\nnop");
        assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
        let ranges: Vec<_> = a
            .mapping_symbols
            .iter()
            .map(|m| (m.offset, m.name))
            .collect();
        assert_eq!(ranges, [(0, "$d"), (1, "$d"), (4, code)]);
    }
}

#[cfg(feature = "arm")]
#[test]
fn thumb_branch_cannot_reach_a_label_shifted_to_an_odd_address() {
    // T16 B encodes imm11:0. Rounding the signed displacement down
    // would silently reach the last data byte instead of the instruction.
    let src = ".syntax unified\n.text 2\nlabel: nop\n.balign 2\nb label\n.text\n.byte 1";
    assert!(errors_for("thumb", src).contains("not a multiple of 2"));
}
