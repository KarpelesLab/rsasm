//! GAS data constructors and layout on little- and big-endian targets.
#![cfg(feature = "x86")]

mod common;
use common::*;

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
