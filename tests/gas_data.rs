//! GAS data constructors and layout on little- and big-endian targets.
#![cfg(feature = "x86")]

mod common;
use common::*;

#[test]
fn truncate_only_out_of_range_constants_and_folded_expressions() {
    use rsasm::assembler::{Assembler, Options};

    let options = Options::new();
    assert!(!options.warn_truncate());
    let options = options.with_warn_truncate(true);
    assert!(options.warn_truncate());
    let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
    asm.assemble_str(
        "constants.s",
        "
        .set limit, 255
        .byte -128, 255, -129, +256, limit+2, -limit-2, 3
        .short -32768, 65535, -32769, 65536+0x1234
        .3byte 0x1abcdef
        .long (1<<32)+7, -4294967299
        .quad 0xffffffffffffffff
    ",
    );
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    assert_eq!(asm.diags.iter().count(), 9);
    assert_eq!(
        hex(&section(&asm, ".text")),
        "80 ff 7f 00 01 ff 03 00 80 ff ff ff 7f 34 12 ef cd ab 07 00 00 00 fd ff ff ff ff ff ff ff ff ff ff ff"
    );
}

#[test]
fn warn_truncate_accepts_only_standalone_wide_integer_literals() {
    use rsasm::assembler::{Assembler, Options};

    let mut asm = Assembler::new(
        rsasm::arch::lookup("x86-64").unwrap(),
        Options::new().with_warn_truncate(true),
    );
    let src = "
        .byte 1,0x10000000000000002,-18446744073709551619,4
        .short +0x1234455667788990abcd
        .quad -0x10000000000000001,0x10000000000000003
    ";
    assert!(errors(src).contains("64 bits"));
    asm.assemble_str("wide.s", src);
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    assert_eq!(asm.diags.iter().count(), 5);
    assert_eq!(
        hex(&section(&asm, ".text")),
        "01 02 fd 04 cd ab ff ff ff ff ff ff ff ff 03 00 00 00 00 00 00 00"
    );
}

#[test]
fn absolute_fields_are_numbers_and_do_not_modify_output_sections() {
    let asm = assemble(
        "
        .byte 0xaa
        .struct 1
        .globl head
    head: .byte .-1, .-2
        .balign 8,,4
    short_skip: .skip 2
        .balign 8,,3
    payload: .long 0
        .dc.a 0
        .sleb128 0
        .uleb128 0
        .fill 2,3
        .ds.w 3
        .dcb.l 2
        .octa 0
    end:
        .if end != .
        .err
        .endif
        .previous
        .byte head, short_skip, payload, end
        ",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [0xaa, 1, 3, 8, 58]);
    assert_eq!(asm.sections.len(), 1);
    assert_eq!(asm.sections[0].align, 1);
    assert!(asm.relocs.is_empty());
    for (name, value) in [("head", 1), ("payload", 8), ("end", 58)] {
        let id = asm
            .symbols
            .lookup(asm.interner.lookup(name).unwrap())
            .unwrap();
        assert_eq!(asm.symbol_number(id), Some(value));
        assert_eq!(asm.symbol_target_section(id), None);
    }
}

#[test]
fn struct_and_offset_share_an_absolute_dot() {
    let src = "
        .struct
    field1:
        .struct field1 + 4
    field2:
        .offset . + 4
    1:  .space 1b
        .eqv saved, .
        . = .+2
    here = .
        .org 5
    field3:
        .offset
    zero:
        .text
        .byte field1, field2, 1b, saved, here, field3, zero
    ";
    assert_eq!(text(src), [0, 4, 8, 16, 18, 5, 0]);
    assert_eq!(
        text(".struct 1\n.fill 1<<30,4\nx:\n.text\n.quad x"),
        0x100000001u64.to_le_bytes()
    );
    assert_eq!(
        text(".offset\n.ds.d 1\n.ds.s 1\n.ds.x 1\n.ds.p 1\nx:\n.text\n.byte x"),
        [32]
    );
    // A repeated switch to absolute updates `.previous`, just as
    // switching to the same numbered subsection twice does.
    assert_eq!(
        text(".struct 1\n.struct 2\n.previous\nx:\n.text\n.byte x"),
        [2]
    );
}

#[test]
fn absolute_selection_survives_push_pop_and_internal_switches() {
    let asm = assemble(
        "
        .text 2
        .byte 20
        .struct -4
    one: .space 5
        .pushsection .data,3
        .byte 9
        .popsection
    two: .zero 2
        .lcomm scratch,4
        .previous
        .byte one, two
        .previous
        .p2align 2
    three:
        .previous
        .byte three
        .text
        .byte 10
        ",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [10, 20, 0xfc, 1, 4]);
    assert_eq!(section(&asm, ".data"), [9]);
    let scratch = asm
        .symbols
        .lookup(asm.interner.lookup("scratch").unwrap())
        .unwrap();
    let (bss, offset) = asm.symbol_target_section(scratch).unwrap();
    assert_eq!(asm.interner.get(asm.section(bss).name), ".bss");
    assert_eq!((offset, asm.section(bss).size), (0, 4));

    let asm = assemble(
        r#"
        .section .owner,"axG",@progbits,sig,comdat
        .struct 0
        .pushsection .copy,"+w"
        .popsection
        .section .other,"?"
        "#,
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    for name in [".copy", ".other"] {
        let output = asm
            .sections
            .iter()
            .find(|s| asm.interner.get(s.name) == name)
            .unwrap();
        assert!(!output.flags.alloc && !output.flags.exec && output.group.is_none());
        assert_eq!(output.flags.write, name == ".copy");
    }
}

#[test]
fn absolute_measurement_uses_fixed_x86_instruction_lengths() {
    let src = "
        .struct
        inc %eax
    inc_size = .
        call helper
    call_end = .
        .nop 3
        .nops 8
    end:
        .text
        .byte inc_size, call_end, end
    ";
    let asm = assemble(src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [2, 7, 10]);
    assert!(asm.relocs.is_empty());
    let id = asm
        .symbols
        .lookup(asm.interner.lookup("helper").unwrap())
        .unwrap();
    assert!(asm.symbols.get(id).used);
    assert_eq!(text_for("i386", src), [1, 6, 9]);
    // Both the immediate and the displacement fit their short forms.
    assert_eq!(
        text(".struct 1\nadd $.,%eax\nmov .(%rbx),%rax\nx:\n.previous\n.byte x"),
        [8]
    );
    assert!(errors(".struct\njmp target").contains("relaxable"));
    #[cfg(feature = "v850")]
    assert_eq!(
        text_for(
            "v850",
            ".byte 10\n.offset 5\n.byte 1\n.struct 12\ntest:\n.text\n.byte test"
        ),
        [10, 0, 0, 0, 0, 1, 12]
    );
}

#[test]
fn absolute_section_rejects_values_and_requires_known_sizes() {
    for stmt in [
        ".byte 1",
        ".long sym",
        ".uleb128 1",
        ".fill 1,2,3",
        ".ascii \"abc\"",
        ".base64 \"Zm9v\"",
        ".float 0",
        ".space sym",
        ".org sym",
        ".offset sym",
        ".struct sym",
    ] {
        let diag = errors(&format!(".struct 0\n{stmt}\nsym = 7"));
        assert!(diag.contains("absolute"), "{stmt}: {diag}");
    }
    assert!(errors(".struct 0\nx:\n.set x,4").contains("already defined"));
    let asm = assemble(".struct 1\n.space 2,5\n.balign 4,9\n.org 6,1\nx:\n.text\n.byte x");
    assert!(!asm.diags.has_errors());
    assert_eq!(
        asm.diags
            .render(&asm.sm, false)
            .matches("ignoring fill value")
            .count(),
        3
    );
    assert_eq!(section(&asm, ".text"), [6]);
}

#[test]
fn leb128_retains_the_sign_of_wide_literals() {
    assert!(errors(".uleb128 0x100000000000000000000000000000000").contains("128-bit"));
    assert_eq!(text(".sleb128 -1"), [0x7f]);
    let max = [vec![0xff; 9], vec![1]].concat();
    assert_eq!(text(".sleb128 0xffffffffffffffff"), max);
    assert_eq!(text(".uleb128 -1"), max);
    assert_eq!(text(".sleb128 (0xffffffffffffffff)"), max);
    assert_eq!(text(".sleb128 0xffffffffffffffff-1"), text(".uleb128 -2"));
    assert_eq!(text(".sleb128 1<<63"), [vec![0x80; 9], vec![1]].concat());
    assert_eq!(
        text(".sleb128 -0x8000000000000001"),
        [vec![0xff; 9], vec![0x7e]].concat()
    );
    assert_eq!(
        text(".sleb128 0x10000000000000000"),
        [vec![0x80; 9], vec![2]].concat()
    );
    assert_eq!(
        text(&format!(".uleb128 {}", u128::MAX)),
        [vec![0xff; 18], vec![3]].concat()
    );
    assert_eq!(
        text(&format!(".sleb128 {}", u128::MAX)),
        [vec![0xff; 18], vec![3]].concat()
    );
    assert_eq!(
        text(".sleb128 0x80000000000000000000000000000000"),
        [vec![0x80; 18], vec![0x7e]].concat()
    );
    assert_eq!(
        text(".uleb128 -0x10000000000000000"),
        [vec![0x80; 9], vec![0xfe], vec![0xff; 35], vec![0x1f]].concat()
    );
}

#[test]
fn leb128_uses_one_byte_for_missing_and_zero_operands() {
    let asm = assemble(".sleb128 ,1,,2,\n.uleb128\n.bss\n.sleb128 0,0\n.uleb128 1-1");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [0, 1, 0, 2, 0, 0]);
    assert_eq!(asm.sections[1].size, 3);
    assert_eq!(
        asm.diags
            .render(&asm.sm, false)
            .matches("zero assumed")
            .count(),
        4
    );
    assert_eq!(
        text(".struct 1\n.uleb128 0,\n.sleb128\nn:\n.previous\n.byte n"),
        [4]
    );
    assert!(errors(".bss\n.sleb128 1").contains("cannot emit data"));
    assert!(errors(".struct\n.sleb128 1").contains("absolute section"));
    let diag = errors(".uleb128 missing\n.sleb128 other");
    assert_eq!(diag.matches("undefined symbol").count(), 2, "{diag}");
    assert!(
        diag.contains("`missing`") && diag.contains("`other`"),
        "{diag}"
    );
}

#[test]
fn fixed_and_relaxable_leb128_operands_share_a_location_counter() {
    let src = "
      start: .uleb128 128, .-start, end-start
        .sleb128 -65, .-start
        .space 128
      end:
    ";
    let bytes = text(src);
    assert_eq!(bytes.len(), 136);
    assert_eq!(bytes[..8], [0x80, 1, 2, 0x88, 1, 0xbf, 0x7f, 7]);
    assert_eq!(
        text("start: .uleb128 128\n.if .-start != 2\n.err\n.endif"),
        [0x80, 1]
    );
}

#[test]
fn gas_joins_quoted_terms_in_labels_and_expressions() {
    let src = r#"
      "field" " size" = 3
      "start""-here": "alias" "-here": .byte 1
      "end-here":
      .byte "field size", "end-" "here"-"start-here", "alias-" "here" - "start" "-here"
      .byte "ex" "ternal"
    "#;
    let asm = assemble(src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [1, 3, 1, 0, 0]);
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(asm.display_name(asm.relocs[0].symbol.unwrap()), "external");
    assert!(errors(r#".globl "a""b""#).contains("trailing"));
}

#[test]
fn byte_reads_quoted_symbols_as_expressions() {
    let asm = assemble(r#".byte "name with spaces",1,"more+names"+2"#);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [0, 1, 0]);
    let refs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| {
            (
                asm.display_name(r.symbol.unwrap()),
                r.offset,
                r.kind,
                r.addend,
            )
        })
        .collect();
    assert_eq!(
        refs,
        [
            ("name with spaces".to_string(), 0, 14, 0),
            ("more+names".to_string(), 2, 14, 2)
        ]
    );
}

#[cfg(feature = "powerpc")]
#[test]
fn powerpc_byte_accepts_a_single_raw_string() {
    for arch in ["powerpc", "powerpc64", "powerpc64le"] {
        assert_eq!(
            text_for(
                arch,
                r#"
            a: .byte "a""b\n\x"
            .byte ""
            .ascii "\n"
            "value" = 7
            .byte "value"
            .byte 1,"value"
            .byte ("value")
            .dc.b "value"
        "#
            ),
            b"a\"b\\n\\x\nvalue\x01\x07\x07\x07"
        );
        for invalid in [r#".byte "a" "b""#, r#".byte "a",1"#, r#".byte "a"+1"#] {
            assert!(errors_for(arch, invalid).contains("trailing"));
        }
        assert_eq!(text_for(arch, r#".byte "a\\""#), b"a\\\\");
        assert!(errors_for(arch, r#".byte "a\""#).contains("double a quote"));
    }
}

#[test]
fn strings_widen_each_byte_and_terminate_each_comma_group() {
    assert_eq!(text(r#".asciz "a" "b","c""#), b"ab\0c\0");
    assert_eq!(text(r#".ascii "a" "b","c""#), b"abc");
    assert_eq!(text(r#".string8 "a","""#), b"a\0\0");
    assert_eq!(
        text(r#".string16 "A" "\377","é""#),
        [65, 0, 255, 0, 0, 0, 0xc3, 0, 0xa9, 0, 0, 0]
    );
    assert_eq!(text(r#".string32 "A""#), [65, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(text(r#".string64 """#), [0; 8]);
    assert!(errors(".string16 4").contains("string literal"));
    assert!(errors(".bss\n.string32 \"A\"").contains("cannot emit data"));
}

#[test]
fn alignment_patterns_are_repeated_in_target_byte_order() {
    for directive in [".balignw 8", ".p2alignw 3"] {
        assert_eq!(
            text(&format!(".short 0\n{directive},0x1234")),
            [0, 0, 0x34, 0x12, 0x34, 0x12, 0x34, 0x12]
        );
        assert_eq!(text(&format!(".short 0\n{directive},0x1234,5")), [0, 0]);
    }
    for directive in [".balignl 8", ".p2alignl 3"] {
        assert_eq!(
            text(&format!(".long 0\n{directive},0x12345678,4")),
            [0, 0, 0, 0, 0x78, 0x56, 0x34, 0x12]
        );
    }
}

#[cfg(feature = "powerpc")]
#[test]
fn wide_units_follow_big_endian_targets() {
    assert_eq!(
        text_for("powerpc", ".string16 \"a\"\n.balignl 8,0x12345678"),
        [0, 97, 0, 0, 0x12, 0x34, 0x56, 0x78]
    );
}

#[test]
fn incbin_reads_a_bounded_range_without_padding() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("gas-data.bin");
    std::fs::write(&path, [0x80, 1, 2, 3, 4, 0xff]).unwrap();
    let source = |args: &str| {
        format!(
            ".byte 10\n.incbin \"{}\"{args}\n.byte 20",
            path.display().to_string().replace('\\', "/")
        )
    };
    assert_eq!(text(&source("")), [10, 0x80, 1, 2, 3, 4, 0xff, 20]);
    assert_eq!(text(&source(",3")), [10, 3, 4, 0xff, 20]);
    assert_eq!(text(&source(",1+2,2")), [10, 3, 4, 20]);
    assert_eq!(text(&source(",4,99")), [10, 4, 0xff, 20]);
    assert_eq!(text(&source(",,1")), [10, 0x80, 20]);
    assert_eq!(text(&source(",1,0")), [10, 20]);
    let measure = source(",1,2")
        .replace(".byte 10", ".struct 10")
        .replace(".byte 20", "end:\n.previous\n.byte end");
    assert_eq!(text(&measure), [10]);
    assert!(errors(&source(",-1")).contains("nonnegative"));
    assert!(errors(&source(",0,-1")).contains("nonnegative"));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn floating_literals_round_once_in_target_precision() {
    for directive in [".float", ".single", ".dc.s"] {
        assert_eq!(
            text(&format!("{directive} 1.5, -0.0, 0f-2e-1")),
            [1.5f32, -0.0, -0.2].map(f32::to_le_bytes).concat()
        );
    }
    for directive in [".double", ".dc.d"] {
        assert_eq!(
            text(&format!("{directive} -1.25")),
            (-1.25f64).to_le_bytes()
        );
    }
    // Exactly half way from 1 to the next normal, then just above.
    assert_eq!(
        hex(&text(".hfloat 1.00048828125,1.00048828125000000001")),
        "00 3c 01 3c"
    );
    assert_eq!(
        hex(&text(".bfloat16 1.00390625,1.00390625000000000001")),
        "80 3f 81 3f"
    );
    assert_eq!(
        hex(&text(".hfloat 65504,65520,5.9604644775390625e-8,-0")),
        "ff 7b 00 7c 01 00 00 80"
    );
    assert_eq!(
        hex(&text(
            ".hfloat 0.0000610053539276123046875,0.00006100535392761230"
        )),
        "00 04 ff 03"
    );
    assert_eq!(
        hex(&text(
            ".dc.x 1.0000000000000000000542101086242752217003726400434970855712890625"
        )),
        "00 00 00 00 00 00 00 80 ff 3f"
    );
    assert_eq!(
        hex(&text(".tfloat 1.0000000000000000001")),
        "01 00 00 00 00 00 00 80 ff 3f"
    );
    assert_eq!(
        hex(&text(".tfloat 3.64519953188247460253e-4951")),
        "01 00 00 00 00 00 00 00 00 00"
    );
    assert_eq!(hex(&text(".tfloat -inf")), "00 00 00 00 00 00 00 80 ff ff");
    for src in [
        ".tfloat 1.e",
        ".double 1.2.3",
        ".float --2",
        ".bfloat16 4junk",
        ".float expr",
    ] {
        assert!(errors(src).contains("floating-point"), "{src}");
    }
    assert!(errors(".bss\n.hfloat 1").contains("cannot emit data"));
}

#[test]
fn gas_repeats_integer_and_floating_fills_in_the_selected_width() {
    assert_eq!(
        hex(&text(
            ".dcb 2,0x1234\n.ds 2,0x1234\n.dcb.b 2,3\n.ds.w 1,1+2"
        )),
        "34 12 34 12 34 12 34 12 03 03 03 00"
    );
    assert_eq!(text(".ds.s 2,1"), 1u32.to_le_bytes().repeat(2));
    assert_eq!(
        text(".ds.d 1,0x123456789abcdef0"),
        0x123456789abcdef0u64.to_le_bytes()
    );
    assert_eq!(
        hex(&text(".ds.x 1,-3\n.ds.p 1,0xffffffffffffffff")),
        "fd ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff ff 00 00"
    );
    assert_eq!(text(".dcb.s 2+1,0f-1.5"), (-1.5f32).to_le_bytes().repeat(3));
    assert_eq!(text(".dcb.d 50,0.125"), 0.125f64.to_le_bytes().repeat(50));
    assert_eq!(text(".dcb.x 2,1.5"), text(".dc.x 1.5,1.5"));
    assert_eq!(text(".dcb.s 1,\n.dcb.d 1\n.dcb.x 2\n.dcb.l 1"), [0; 36]);
    assert_eq!(text(".ds.w forward\n.set forward,3"), [0; 6]);
    assert!(errors(".dcb.d 1,bad").contains("floating-point"));
    assert!(errors(".dcb.x 0x1000001,1.5").contains("out of range"));
    assert!(errors(".ds.w -1,0").contains("out of range"));

    let asm = assemble(".bss\n.dcb.w 3\n.dcb.d 2\n.ds.p 1,0");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(asm.sections[1].size, 32);
}

#[test]
fn gas_data_tracks_target_specific_storage_and_alignment() {
    #[cfg(feature = "m68k")]
    assert_eq!(
        hex(&text_for("m68k", ".dcb.x 1,1.5\n.dc.x -1.5")),
        "3f ff 00 00 c0 00 00 00 00 00 00 00 bf ff 00 00 c0 00 00 00 00 00 00 00"
    );
    #[cfg(feature = "powerpc")]
    {
        assert_eq!(
            hex(&text_for("powerpc", ".ds.w 2,0x1234\n.dcb.s 1,1")),
            "12 34 12 34 3f 80 00 00"
        );
        assert_eq!(text_for("powerpc", ".dcb.x 1\n.ds.x 1"), [0; 24]);
        assert!(errors_for("powerpc", ".dcb.x 1,1.5").contains("extended"));
    }
    #[cfg(feature = "superh")]
    assert_eq!(
        hex(&text_for("sh", ".byte 1\n.dc.s 1\n.dc.x 1.5")),
        "01 3f 80 00 00 3f ff c0 00 00 00 00 00 00 00"
    );
    #[cfg(feature = "arm")]
    assert_eq!(text_for("arm", ".dcb.x 1\n.dcb.x 1,0"), [0; 22]);
    #[cfg(feature = "retro")]
    assert_eq!(text_for("z80", ".ds 2,1\n.ds.w 1,1"), [1, 1, 1, 0]);
}

#[test]
fn octa_uses_all_128_bits_and_addresses_follow_the_abi() {
    let x = 0x123456789abcdef0fedcba9876543210u128;
    assert_eq!(
        text(".octa 0x123456789abcdef0fedcba9876543210, 0xffffffffffffffff,-1"),
        [x, u128::from(u64::MAX), u128::MAX]
            .map(u128::to_le_bytes)
            .concat()
    );
    assert_eq!(text(&format!(".octa {}", u128::MAX)), [255; 16]);
    assert!(errors(".octa 0x100000000000000000000000000000000").contains("128-bit"));
    assert!(errors(".octa -").contains("128-bit"));
    assert_eq!(text(".code16\n.dc.a 123"), 123u64.to_le_bytes());
    assert_eq!(text_for("i386", ".dc.a 123"), 123u32.to_le_bytes());
    #[cfg(feature = "powerpc")]
    assert_eq!(
        text_for(
            "powerpc",
            ".octa 0x123456789abcdef0fedcba9876543210\n.float 1"
        ),
        [x.to_be_bytes().as_slice(), &1f32.to_be_bytes()].concat()
    );
}

#[test]
fn nop_emits_whole_instructions_and_consumes_a_location() {
    assert_eq!(text(".nop\n.nop 0\n.nop -1\n.nop 1+3"), [0x90; 7]);
    assert_eq!(text(".nop 513"), [0x90; 513]);
    assert!(errors(".nop 0x10000001").contains("256 MiB"));
    assert!(errors(".nop n\n.set n,4").contains("absolute"));
    assert!(errors(".bss\n.nop 4").contains("cannot emit data"));
    let emit = |items| {
        let asm = assemble(&format!(
            ".file 1 \"t.c\"\n.loc 1 9\n{items}\n.loc 1 10\nret"
        ));
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        section(&asm, ".debug_line")
    };
    assert_eq!(emit(".nop 3"), emit("nop\nnop\nnop"));
    for arch in [
        "x86-64",
        "i386",
        #[cfg(feature = "arm")]
        "thumb",
        #[cfg(feature = "arm")]
        "arm",
        #[cfg(feature = "aarch64")]
        "aarch64",
        #[cfg(feature = "powerpc")]
        "powerpc",
        #[cfg(feature = "riscv")]
        "riscv64",
        #[cfg(feature = "m68k")]
        "68000",
    ] {
        let one = text_for(arch, "nop");
        assert_eq!(
            text_for(arch, ".nop 5"),
            one.repeat(5usize.div_ceil(one.len())),
            "{arch}"
        );
    }
}

#[test]
fn location_counter_is_shared_within_one_expression_and_moves_between_items() {
    let asm = assemble_for(
        "x86-64",
        "
base: .long .-base, 1+(. - base), (. - base) + (. - base)
      .long -(-(.-base)), .-(base+2)
",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "00 00 00 00 05 00 00 00 10 00 00 00 0c 00 00 00 0e 00 00 00"
    );
    assert!(asm.relocs.is_empty());
}

#[test]
fn unary_operators_fold_only_fixed_label_differences() {
    let asm = assemble_for(
        "x86-64",
        "
begin: .long -(end-begin), ~(end-begin)
       .long !(end-begin), !(begin-begin)
       .long external - (-(end-begin))
end:
",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&section(&asm, ".text")[..16]),
        "ec ff ff ff eb ff ff ff 00 00 00 00 01 00 00 00"
    );
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(asm.relocs[0].addend, 20);
    for src in [".long -external", "a: .long ~(b-a)\n.data\nb: .byte 0"] {
        assert!(!errors_for("x86-64", src).is_empty());
    }
}
