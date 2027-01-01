//! Directive behaviour, including the error cases.

#![cfg(feature = "x86")]

mod common;
use common::*;

#[test]
fn data_directives_respect_width_and_endianness() {
    assert_eq!(text(".byte 1, 2, 0xff"), vec![1, 2, 0xff]);
    assert_eq!(text(".short 0x1234"), vec![0x34, 0x12]);
    assert_eq!(text(".long 0x11223344"), vec![0x44, 0x33, 0x22, 0x11]);
    assert_eq!(
        text(".quad 0x1122334455667788"),
        vec![0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]
    );
    // `.word` is two bytes on x86, matching GNU as.
    assert_eq!(text(".word 1").len(), 2);
    // Negative values fill the field.
    assert_eq!(text(".byte -1"), vec![0xff]);
    assert_eq!(text(".long -1"), vec![0xff; 4]);
}

#[test]
fn gas_operator_precedence() {
    assert_eq!(text(".long 1<<4-1"), [15, 0, 0, 0]);
    assert_eq!(
        text(".byte 1+2<<3,1<<2+1,1+2&2,1|2&2,1||1&&0,1<<3*2"),
        [17, 5, 3, 2, 1, 16]
    );
    assert_eq!(text(".if 1<<2+1 == 5\n.byte 42\n.endif"), [42]);
    // NASM §3.5 places addition above shifts and the bitwise operators.
    assert_eq!(
        text_dialect(
            "x86-64",
            rsasm::lexer::Dialect::Nasm,
            "db 1<<4-1,1+2<<3,1<<2+1,1+2&2,1|2&2"
        ),
        [8, 24, 8, 2, 3]
    );
}

#[test]
fn string_directives() {
    assert_eq!(text(r#".ascii "hi""#), b"hi".to_vec());
    assert_eq!(text(r#".asciz "hi""#), b"hi\0".to_vec());
    assert_eq!(text(r#".string "a\nb""#), b"a\nb\0".to_vec());
    assert_eq!(text(r#".ascii "a", "b""#), b"ab".to_vec());
}

#[test]
fn base64_decodes_each_argument_and_preserves_binary_data() {
    // The padding belongs to each string. No separator or NUL is added.
    let asm = assemble(
        r#"
.data
first:
.base64 "Zg==", "b28=", "YmFy", "AAH+/w=="
last:
.byte last-first
"#,
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".data"), b"foobar\x00\x01\xfe\xff\x0a");
    let src = format!(".base64 \"{}TQ==\"", "QUJD".repeat(4096));
    let mut expected = b"ABC".repeat(4096);
    expected.push(b'M');
    assert_eq!(text(&src), expected);
    #[cfg(feature = "retro")]
    assert_eq!(text_for("unsp", r#".base64 "Zg==", "b28=""#), b"foo\0");
}

#[test]
fn base64_checks_literals_separators_and_padding() {
    for (args, expected) in [
        ("", "expected a string"),
        ("1234", "double-quoted"),
        (r#""YQ==","#, "double-quoted"),
        (r#""YQ==" "Yg==""#, "comma"),
        (r#""""#, "multiple of four"),
        (r#""TQ""#, "multiple of four"),
        (r#""TQ=""#, "multiple of four"),
        (r#""TW", "Fu""#, "multiple of four"),
        (r#""=AAA""#, "padding"),
        (r#""A===""#, "padding"),
        (r#""AA=A""#, "padding"),
        (r#""QQ==QUJD""#, "padding"),
        (r#""AA_+""#, "invalid character"),
        (r#""A AA""#, "invalid character"),
        ("\"A\tAA\"", "invalid character"),
        (r#""\x51Q==""#, "escapes"),
        ("\"QU\nJD\"", "unterminated"),
    ] {
        let message = errors(&format!(".base64 {args}"));
        assert!(message.contains(expected), "{args:?}: {message}");
    }
    assert!(errors(".bss\n.base64 \"QUJD\"").contains("cannot emit data"));
}

#[test]
fn leb128_encoding() {
    assert_eq!(text(".uleb128 0"), vec![0]);
    assert_eq!(text(".uleb128 624485"), vec![0xe5, 0x8e, 0x26]);
    assert_eq!(text(".sleb128 -2"), vec![0x7e]);
    assert_eq!(text(".sleb128 -127"), vec![0x81, 0x7f]);
    assert_eq!(
        text("start: .byte 0\n.uleb128 .-start, .-start, .-start"),
        [0, 1, 2, 3]
    );
    assert_eq!(
        text("start: .sleb128 64, .-start, .-start"),
        [0xc0, 0, 2, 3]
    );
}

#[test]
fn space_fill_and_zero() {
    assert_eq!(text(".space 4"), vec![0; 4]);
    assert_eq!(text(".space 3, 0xaa"), vec![0xaa; 3]);
    assert_eq!(text(".zero 2"), vec![0, 0]);
    assert_eq!(text(".zero 3,2"), [2, 2, 2]);
    // `.fill count, size, value` writes `count` items of `size` bytes.
    assert_eq!(
        text(".fill 3, 2, 0x4142"),
        vec![0x42, 0x41, 0x42, 0x41, 0x42, 0x41]
    );
    assert_eq!(text(".fill 4"), vec![0; 4]);
    assert_eq!(text(".fill 1,8,-1"), [255, 255, 255, 255, 0, 0, 0, 0]);
    assert_eq!(
        text(".fill 2,5,0x123456789"),
        [0x89, 0x67, 0x45, 0x23, 0].repeat(2)
    );
    #[cfg(feature = "sparc")]
    assert_eq!(
        text_for("sparc", ".fill 1,6,0x123456789"),
        [0x23, 0x45, 0x67, 0x89, 0, 0]
    );
}

#[test]
fn fills_keep_their_own_pattern_and_the_following_fixup_offsets() {
    let src = "\
        .byte 0xf0
        .fill 137, 3, 0xabcdef
        .space 17, -2
        .org 435, 0x5d
        .balign 8, 0x4b
        .byte 0xee
        .space 3, external+2
        .long next
        next: ret
    ";
    let asm = assemble(src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let mut want = vec![0xf0];
    want.extend([0xef, 0xcd, 0xab].repeat(137));
    want.extend([0xfe; 17]);
    want.resize(435, 0x5d);
    want.resize(440, 0x4b);
    want.extend([0xee, 0, 0, 0, 0, 0, 0, 0, 0xc3]);
    assert_eq!(section(&asm, ".text"), want);
    let fields: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    // ELF x86-64 uses R_X86_64_8 at each symbolic fill and R_X86_64_32
    // against the section for the local address that follows them.
    assert_eq!(
        fields,
        [(441, 14, 2), (442, 14, 2), (443, 14, 2), (444, 10, 448)]
    );
    let obj = rsasm::output::elf::build(&asm).unwrap();
    assert!(obj.windows(want.len()).any(|b| b == want));
}

#[test]
fn space_requires_an_absolute_size_and_a_resolvable_fill() {
    assert!(errors(".byte 7\nlab: .space lab").contains("absolute"));
    assert!(errors("a: nop\n.data\nb: .space b-a").contains("absolute"));
    assert_eq!(text("a: .short 7\nb: .space b-a,b-a"), [7, 0, 2, 2]);
    for src in [".space 3,missing", ".space 3,4/0"] {
        let asm = assemble_flat(src, 0);
        assert!(asm.diags.has_errors(), "{src}");
    }
    assert!(errors(".space 3,4/0").contains("division by zero"));
    let asm = assemble_flat("a: .space 3,a", 42);
    assert!(!asm.diags.has_errors());
    assert_eq!(section(&asm, ".text"), [42; 3]);
}

#[test]
fn alignment() {
    // An explicit fill byte is honoured.
    assert_eq!(
        text(".byte 1\n.p2align 3, 0xcc\n.byte 2"),
        vec![1, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 2]
    );
    // `.align` counts bytes on x86, not powers of two.
    assert_eq!(text(".byte 1\n.align 2, 0\n.byte 2"), vec![1, 0, 2]);
    // Already-aligned means no padding.
    assert_eq!(text(".short 1\n.balign 2, 0\n.byte 2"), vec![1, 0, 2]);
    // The maximum-skip form gives up rather than pad too far.
    assert_eq!(text(".byte 1\n.balign 8, 0, 2\n.byte 2"), vec![1, 2]);
    assert_eq!(
        text(".byte 1\n.balign 4, 0, 8\n.byte 2"),
        vec![1, 0, 0, 0, 2]
    );
    // A data section pads with zeroes by default.
    let asm = assemble(".data\n.byte 1\n.balign 4\n.byte 2");
    assert_eq!(section(&asm, ".data"), vec![1, 0, 0, 0, 2]);
}

#[test]
fn executable_sections_pad_with_no_ops() {
    // Padding in `.text` has to stay executable, so it is filled with real
    // no-ops rather than zeroes.
    let out = text("nop\n.balign 8\nret");
    assert_eq!(out.len(), 9);
    assert_eq!(out[0], 0x90);
    assert_eq!(out[8], 0xc3);
    // The 7-byte no-op is `0f 1f 80 00 00 00 00`; what matters is that the
    // padding starts an instruction rather than being a run of zero bytes,
    // which would decode as `add %al, (%rax)`.
    assert!(
        matches!(out[1], 0x90 | 0x66 | 0x0f),
        "padding should start a no-op: {out:02x?}"
    );
}

#[test]
fn org_moves_the_location_counter() {
    assert_eq!(text(".byte 1\n.org 4\n.byte 2"), vec![1, 0, 0, 0, 2]);
    assert_eq!(
        text(".byte 1\n.org 4, 0xff\n.byte 2"),
        vec![1, 0xff, 0xff, 0xff, 2]
    );
    assert_eq!(text(".byte 1\n. = . + 3\n.byte 2"), vec![1, 0, 0, 0, 2]);
    assert!(errors(".byte 1\n.byte 2\n.org 1").contains("cannot move backwards"));
}

#[test]
fn set_and_expressions() {
    assert_eq!(text(".set n, 4\n.byte n, n*n"), vec![4, 16]);
    assert_eq!(text(".equ n, 1+2*3\n.byte n"), vec![7]);
    assert_eq!(text("n = 5\n.byte n"), vec![5]);
    // `.set` may be redefined; a label may not.
    assert_eq!(text(".set n, 1\n.byte n\n.set n, 2\n.byte n"), vec![1, 2]);
    assert!(errors("foo: nop\nfoo: nop").contains("already defined"));
    assert!(errors(".equiv n, 1\n.equiv n, 2").contains("already defined"));
    assert!(errors(".set a, b\n.set b, a\n.byte a").contains("circular"));
}

#[test]
fn assignments_use_the_value_at_each_reference() {
    assert_eq!(text(".set n,1\n.set n,n+1\n.byte n"), [2]);
    assert_eq!(text("n=1\nn=n+1\n.byte n"), [2]);
    assert_eq!(text(".set n,1\n.space n,n\n.set n,2\n.byte n"), [1, 2]);
    assert_eq!(text(".set n,1\n.set a,n+2\n.set n,5\n.byte a"), [3]);
}

#[test]
fn assignments_and_common_blocks_respect_prior_definitions() {
    use rsasm::symbol::SymbolValue;
    for src in [
        "x: nop\n.set x,3",
        "x: nop\n.comm x,8",
        ".equiv x,1\n.set x,2",
        ".set x,1\n.equiv x,2",
        ".comm x,8\n.set x,3",
        ".equiv x,1\n.comm x,8",
    ] {
        assert!(errors(src).contains("already defined"), "{src}");
    }
    for (old, new) in [(16, 4), (4, 16)] {
        let asm = assemble(&format!(".comm x,{old}\n.comm x,{new}"));
        assert!(!asm.diags.has_errors());
        assert!(asm.diags.render(&asm.sm, false).contains("ignoring size"));
        let id = asm
            .symbols
            .lookup(asm.interner.lookup("x").unwrap())
            .unwrap();
        assert!(
            matches!(asm.symbols.get(id).value, SymbolValue::Common {size, align, ..} if (size, align) == (old,old))
        );
    }
}

#[test]
fn label_arithmetic() {
    // A distance between two labels in one section is a constant, so it
    // resolves even in relocatable output.
    assert_eq!(text("a: nop\nnop\nb:\n.byte b - a"), vec![0x90, 0x90, 2]);
    assert_eq!(text("a:\n.long . - a\n"), vec![0, 0, 0, 0]);
    // GNU as resolves nested arithmetic on forward differences once the
    // alignment and both label offsets are known.
    let asm = assemble(".byte (b-a)/2, (b-a)*2, (b-a)&7\na: nop\n.balign 8,0\nb:");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [2, 10, 5, 0x90, 0, 0, 0, 0]);
    assert!(asm.relocs.is_empty());
    for src in ["a:.byte (b-a)/2\n.data\nb:", ".byte (b-a)*2", "a:.byte a/2"] {
        assert!(assemble(src).diags.has_errors(), "{src}");
    }
    // A bare label address is not: it needs a relocation.
    assert_eq!(text("nop\na:\n.byte a"), vec![0x90, 0]);
    let asm = assemble_flat("nop\na:\n.byte a", 0);
    assert_eq!(section(&asm, ".text"), vec![0x90, 1]);
}

#[test]
fn numeric_local_labels() {
    // Backward and forward references pick the nearest matching label.
    assert_eq!(text("1: nop\n.byte 1b"), vec![0x90, 0]);
    // A forward reference in relocatable output leaves a hole for the
    // linker; resolved absolutely it is just the offset.
    assert_eq!(text(".byte 1f\nnop\n1: nop"), vec![0, 0x90, 0x90]);
    let asm = assemble_flat(".byte 1f\nnop\n1: nop", 0);
    assert_eq!(section(&asm, ".text"), vec![2, 0x90, 0x90]);
    // The same number can be reused; each `1:` starts a new scope.
    assert_eq!(
        text("1: nop\n.byte 1b\n1: nop\n.byte 1b"),
        vec![0x90, 0, 0x90, 0]
    );
    // Each `1:` opens a new scope, so the second `1b` sees the second label.
    let asm = assemble_flat("1: nop\n.byte 1b\n1: nop\n.byte 1b", 0);
    assert_eq!(section(&asm, ".text"), vec![0x90, 0, 0x90, 2]);
    assert!(errors(".byte 1b").contains("no previous local label"));
    assert!(errors("jmp 1f").contains("no local label"));
}

#[test]
fn conditional_assembly() {
    assert_eq!(text(".if 1\n.byte 1\n.else\n.byte 2\n.endif"), vec![1]);
    assert_eq!(text(".if 0\n.byte 1\n.else\n.byte 2\n.endif"), vec![2]);
    assert_eq!(text(".set x,1\n.ifdef x\n.byte 1\n.endif"), vec![1]);
    assert_eq!(text(".ifndef nope\n.byte 1\n.endif"), vec![1]);
    assert_eq!(
        text(".if 0\n.byte 1\n.elseif 1\n.byte 2\n.else\n.byte 3\n.endif"),
        vec![2]
    );
    // Only the first true branch runs.
    assert_eq!(text(".if 1\n.byte 1\n.elseif 1\n.byte 2\n.endif"), vec![1]);
    // A false outer branch keeps its inner branches off, whatever they say.
    assert_eq!(
        text(
            ".if 0\n  .if 1\n    .byte 1\n  .else\n    .byte 2\n  .endif\n.else\n  .byte 3\n.endif"
        ),
        vec![3]
    );
    assert!(errors(".if 1\n.byte 1").contains("unterminated"));
    assert!(errors(".endif").contains("without a matching"));
    assert!(errors(".if 1\n.else\n.else\n.endif").contains("duplicate `.else`"));
}

#[test]
fn comparisons_cancel_the_same_undefined_symbol_through_aliases() {
    let src = "
        .equiv y,x
        .equiv z,y+1
        .if x <> x
          .err
        .endif
        .if z-1 <> x
          .err
        .endif
        .if z == x
          .err
        .endif
        .if y < z
          .byte 9
        .endif
        .if y >= x
          .byte 10
        .endif
        .equiv x,0
    ";
    assert_eq!(text(src), [9, 10]);
    assert!(errors(".if x < y\n.endif").contains("must be absolute"));
    assert!(errors(".if x-y < x-y\n.endif").contains("must be absolute"));
}

#[test]
fn signed_conditionals_test_an_absolute_expression_against_zero() {
    for (comparison, expected) in [
        (".ifgt", vec![3]),
        (".ifge", vec![2, 3]),
        (".iflt", vec![1]),
        (".ifle", vec![1, 2]),
        (".ifeq", vec![2]),
        (".ifne", vec![1, 3]),
    ] {
        let mut src = String::from(".set n, 2\n");
        for i in 1..=3 {
            src.push_str(&format!("{comparison} {i}-n\n.byte {i}\n.endif\n"));
        }
        assert_eq!(text(&src), expected, "{comparison}");
    }
    // A reference to a symbol is not its definition.
    assert_eq!(
        text(
            ".globl x\n.ifnotdef x\n.byte 1\n.endc\nx:\n.ifnotdef x\n.err\n.elsec\n.byte 2\n.endc"
        ),
        [1, 2]
    );
}

#[test]
fn conditional_text_and_c_string_comparisons() {
    let source = r#"
        .ifc %r8, %r8  # no expression evaluation
        .byte 1
        .endif
        .ifnc Name,name
        .byte 2
        .endif
        .ifc ,
        .byte 3
        .endif
        .ifc 1,01
        .err
        .endif
        .ifnc a,a,b
        .byte 4
        .endif
        .ifc "\141","a"
        .err
        .endif
        .ifeqs "x,\141","x,a"
        .byte 5
        .endif
        .ifnes "\377","\376"
        .byte 6
        .endif
        .ifeqs "",""
        .byte 7
        .endif
    "#;
    assert_eq!(text(source), [1, 2, 3, 4, 5, 6, 7]);
    // Single quotes group text in this directive only.
    assert_eq!(
        text("here: .IFC 'x, y','x, y'\n.byte 'a\n.endif\n.ifnc 'a b','ab'\n.byte 'b\n.endif"),
        b"ab"
    );
}

#[test]
fn string_conditionals_check_both_operands_and_trailing_text() {
    for (input, message) in [
        (".ifc one", "comma-separated"),
        (".ifnc 'a','a' extra", "comma-separated"),
        (r#".ifeqs "a" "b""#, "between strings"),
        (r#".ifnes a,"b""#, "double-quoted"),
        (r#".ifeqs "a","#, "double-quoted"),
        (r#".ifeqs "a","a","a""#, "trailing tokens"),
        (r#".ifeqs "a","a\0""#, "NUL byte"),
    ] {
        let e = errors(&format!("{input}\n.endif"));
        assert!(e.contains(message), "{input} {e}");
    }
}

#[test]
fn inactive_branches_nest_and_skip_operand_checks() {
    for directive in [
        ".if",
        ".ifeq",
        ".ifne",
        ".iflt",
        ".ifgt",
        ".ifge",
        ".ifle",
        ".ifb",
        ".ifnb",
        ".ifc",
        ".ifnc",
        ".ifeqs",
        ".ifnes",
        ".ifdef",
        ".ifndef",
        ".ifnotdef",
    ] {
        let source = format!(
            ".if 0\n{directive} unknown\n.err\n.elsec\n.err\n.endc\n.err\n.elif 1\n.byte 1\n.endif"
        );
        assert_eq!(text(&source), [1], "{directive}");
    }
}

#[test]
fn sections() {
    let asm = assemble(".text\nnop\n.data\n.byte 1\n.text\nret\n");
    assert_eq!(section(&asm, ".text"), vec![0x90, 0xc3]);
    assert_eq!(section(&asm, ".data"), vec![1]);

    // `.pushsection` / `.popsection` nest.
    let asm = assemble("nop\n.pushsection .data\n.byte 1\n.popsection\nret\n");
    assert_eq!(section(&asm, ".text"), vec![0x90, 0xc3]);
    assert_eq!(section(&asm, ".data"), vec![1]);

    // `.previous` swaps back and forth.
    let asm = assemble("nop\n.data\n.byte 1\n.previous\nret\n");
    assert_eq!(section(&asm, ".text"), vec![0x90, 0xc3]);

    // A custom section keeps the flags it was given.
    let asm = assemble(".section .mine,\"ax\",@progbits\nnop\n");
    let s = asm
        .sections
        .iter()
        .find(|s| asm.interner.get(s.name) == ".mine")
        .unwrap();
    assert!(s.flags.alloc && s.flags.exec && !s.flags.write);
}

#[test]
fn bss_rejects_data() {
    assert!(errors(".bss\n.byte 1").contains("allocates no file space"));
    // But it still tracks size.
    let asm = assemble(".bss\n.space 16");
    let s = asm
        .sections
        .iter()
        .find(|s| asm.interner.get(s.name) == ".bss")
        .unwrap();
    assert_eq!(s.size, 16);
}

#[test]
fn diagnostics_point_at_the_problem() {
    let e = errors("movq %rax");
    assert!(e.contains("operand"), "{e}");
    assert!(e.contains("test.s:1:1"), "{e}");

    let e = errors("movq %nosuch, %rax");
    assert!(e.contains("unknown register `%nosuch`"), "{e}");

    let e = errors("frobnicate %rax");
    assert!(e.contains("unknown instruction `frobnicate`"), "{e}");

    let e = errors(".nosuchdirective");
    assert!(e.contains("unknown directive"), "{e}");

    let e = errors(".byte 300");
    assert!(e.contains("does not fit in 1 byte"), "{e}");

    let e = errors(".arch nosucharch");
    assert!(
        e.contains("unknown architecture") && e.contains("x86-64"),
        "{e}"
    );
}

#[test]
fn diagnostics_survive_after_the_first_error() {
    let e = errors("frobnicate\nzimzam\n.byte 300\n");
    assert!(e.contains("frobnicate"), "{e}");
    assert!(e.contains("zimzam"), "{e}");
    assert!(e.contains("does not fit"), "{e}");
}

#[test]
fn symbol_attributes() {
    use rsasm::symbol::{Binding, SymType, Visibility};
    let asm = assemble(
        ".globl g\n.weak w\n.hidden h\n.type f, @function\n\
         g: nop\nw: nop\nh: nop\nf: nop\n.size f, 1\n",
    );
    let find = |n: &str| {
        asm.symbols
            .iter()
            .find(|(_, s)| asm.interner.get(s.name) == n)
            .map(|(_, s)| s)
            .unwrap_or_else(|| panic!("no symbol `{n}`"))
    };
    assert_eq!(find("g").binding, Binding::Global);
    assert_eq!(find("w").binding, Binding::Weak);
    assert_eq!(find("h").visibility, Visibility::Hidden);
    assert_eq!(find("f").ty, SymType::Func);
}

#[test]
#[cfg(feature = "sparc")]
fn a_symbol_type_may_carry_any_of_the_three_sigils() {
    use rsasm::symbol::SymType;
    // Which one a target's source uses is whichever is not already taken:
    // `@` starts a comment on ARM and `%` names a register on SPARC, where
    // GNU as and llvm-mc both write `.type sym, #function`.
    // `#` is a comment on x86, so that spelling is checked where it is used.
    for (arch, src) in [
        ("x86-64", ".type f, @function\n"),
        ("x86-64", ".type f, %function\n"),
        ("x86-64", ".type f, STT_FUNC\n"),
        ("sparc", ".type f, #function\n"),
        ("sparc", ".type f, STT_FUNC\n"),
    ] {
        let asm = assemble_for(arch, src);
        assert!(
            !asm.diags.has_errors(),
            "{src}: {}",
            asm.diags.render(&asm.sm, false)
        );
        let s = asm
            .symbols
            .iter()
            .find(|(_, s)| asm.interner.get(s.name) == "f")
            .expect("no symbol `f`")
            .1;
        assert_eq!(s.ty, SymType::Func, "{src}");
    }
}

#[test]
fn error_and_warning_directives() {
    assert!(errors(r#".error "boom""#).contains("boom"));
    let asm = assemble(r#".warning "careful""#);
    assert!(!asm.diags.has_errors());
    assert!(asm.diags.render(&asm.sm, false).contains("careful"));
}

#[test]
fn word_takes_its_width_from_the_target() {
    // x86 keeps the 16-bit word of the 8086.
    assert_eq!(text(".word 1").len(), 2);
    // The fixed-width synonyms do not depend on the target at all.
    assert_eq!(text(".half 1").len(), 2);
    assert_eq!(text(".dword 1").len(), 8);
    assert_eq!(text(".xword 1").len(), 8);
}

#[test]
#[cfg(feature = "sparc")]
fn word_is_four_bytes_on_sparc() {
    // Measured against llvm-mc, which agrees with GNU as here.
    assert_eq!(text_for("sparc", ".word 1"), vec![0, 0, 0, 1]);
}

#[test]
#[cfg(feature = "mips")]
fn word_is_four_bytes_on_mips() {
    assert_eq!(text_for("mips", ".word 1"), vec![0, 0, 0, 1]);
    assert_eq!(text_for("mipsel", ".word 1"), vec![1, 0, 0, 0]);
}

#[test]
fn a_set_option_the_backend_does_not_know_is_explained() {
    // `.set noreorder` means something on MIPS and nothing on x86; the error
    // should say so rather than calling `.set` an unknown directive.
    let e = errors(".set noreorder\n");
    assert!(
        e.contains("not an option the `x86-64` backend understands"),
        "{e}"
    );
    assert!(e.contains(".set name, value"), "{e}");
}

#[test]
fn an_unknown_relocation_modifier_in_data_is_an_error() {
    // It used to fall back to the plain data relocation, which is a different
    // program: `.quad foo@bogus` became an absolute reference to `foo`.
    let e = errors(".quad foo@bogus\n");
    assert!(e.contains("`@bogus` is not a relocation modifier"), "{e}");
    // A modifier the target does know still selects its relocation: in an
    // eight-byte field that is the 64-bit form, as `as --64` writes it.
    let asm = assemble(".quad foo@GOTPCREL\n");
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.relocs[0].kind, 28, "R_X86_64_GOTPCREL64");
}

#[test]
fn an_unknown_relocation_modifier_in_an_operand_is_an_error() {
    // The instruction path used to fall back to the fixup's own relocation,
    // so `movl x@FOOBAR(%rip), %eax` quietly became an ordinary reference to
    // `x`; GNU as calls it junk after the expression.
    let e = errors("movl x@FOOBAR(%rip), %eax\n");
    assert!(
        e.contains("`@foobar` is not a relocation modifier the `x86-64` backend supports"),
        "{e}"
    );
    // A modifier the target does know still picks its relocation.
    let asm = assemble("movl x@GOTPCREL(%rip), %eax\n");
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.relocs[0].kind, 41, "R_X86_64_GOTPCRELX");
}

#[test]
fn an_unknown_relocation_modifier_is_an_error_on_every_target() {
    // Every backend refuses one, whether it has modifiers of its own, reads
    // them while encoding (PowerPC, SPARC) or has none at all (m68k).
    for (arch, src) in [
        #[cfg(feature = "aarch64")]
        ("aarch64", "bl x@FOOBAR\n"),
        #[cfg(feature = "riscv")]
        ("riscv64", "call x@foobar\n"),
        #[cfg(feature = "mips")]
        ("mips", "j x@foobar\n"),
        #[cfg(feature = "sparc")]
        ("sparc", "call x@foobar\n"),
        #[cfg(feature = "powerpc")]
        ("powerpc", "addi 3, 3, x@foobar\n"),
        #[cfg(feature = "m68k")]
        ("m68k", "move.l x@FOOBAR(%a0), %d0\n"),
        #[cfg(feature = "v850")]
        ("v850", "jr x@foobar\n"),
        #[cfg(feature = "rx")]
        ("rx", "bsr x@foobar\n"),
        #[cfg(feature = "avr")]
        ("avr51", "ldi r16, x@foobar\n"),
        #[cfg(feature = "msp430")]
        ("msp430", "mov #x@foobar, r5\n"),
    ] {
        let e = errors_for(arch, src);
        assert!(!e.is_empty(), "{arch} accepted `{src}`");
    }
}

#[test]
fn flat_output_sizes_see_real_addresses() {
    // During layout a flat image's labels used to sit at their offset within
    // the section rather than at base + offset, so this went negative.
    let asm = assemble_flat(
        "start:\n.space start + 4 - 0x8000, 0xaa\n.byte 0xbb\n",
        0x8000,
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), vec![0xaa, 0xaa, 0xaa, 0xaa, 0xbb]);
}

#[test]
fn range_errors_name_the_actual_limit() {
    // A short jump that cannot be relaxed further, forced through `.byte`
    // arithmetic, so the message comes from the core.
    let e = errors("a:\n.byte a - b\n.space 300\nb:\n");
    assert!(e.contains("out of range (-128 to 255)"), "{e}");
}

#[test]
fn a_true_comparison_is_minus_one_as_in_gnu_as() {
    // GNU as: comparisons give -1, while `!`, `&&` and `||` give 1.
    assert_eq!(
        hex(&text(
            ".byte 1<2, 2<1, 1==1, 1!=1, 3>=2, 1<>2, !0, !5, 1&&2, 0||3\n"
        )),
        "ff 00 ff 00 ff ff 01 00 01 01"
    );
    assert_eq!(
        hex(&text(
            ".if 1<2\n.byte 7\n.endif\n.if (2<1)\n.byte 8\n.endif\n.byte (1<2)&3, -(1==1)\n"
        )),
        "07 03 01"
    );
}

#[test]
fn literal_runs_keep_expression_boundaries_and_fixup_offsets() {
    assert_eq!(
        text(".byte 0,255,1+2,4,5,-1,6,7,8<<1,9"),
        [0, 255, 3, 4, 5, 255, 6, 7, 16, 9]
    );
    assert_eq!(text(".byte 1,0xffffffffffffffff,3"), [1, 255, 3]);
    assert_eq!(
        text(".byte +1,-2,-128,-(1+2),-1+4, --2, -0xffffffffffffffff"),
        [1, 254, 128, 253, 3, 2, 1]
    );
    assert_eq!(text(".quad -0x8000000000000000"), i64::MIN.to_le_bytes());
    assert_eq!(text("start: .byte 1,2,.-start,4,.-start"), [1, 2, 2, 4, 4]);
    assert_eq!(
        text(".3byte 0x112233,0xabcdef"),
        [0x33, 0x22, 0x11, 0xef, 0xcd, 0xab]
    );
    #[cfg(feature = "powerpc")]
    assert_eq!(
        text_for("powerpc", ".3byte 0x112233,0xabcdef"),
        [0x11, 0x22, 0x33, 0xab, 0xcd, 0xef]
    );
    let a = assemble(".long -1,+2,external+8,3,-4,other");
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [8, 20]
    );
    for src in [
        ".byte 1,2,",
        ".long 1,,3",
        ".short 0,1,65536",
        ".byte 256,0,2",
        ".byte +256,0,-2",
        ".byte 1,-129",
        ".byte 1,-2,",
        ".byte 1,+",
        ".bss\n.byte 0,0,2",
    ] {
        errors(src);
    }
}

#[test]
fn gas_string_escapes_accept_uppercase_hex_and_unix_octal_digits() {
    assert_eq!(
        text(r#".ascii "\x41\X42\008\009\8\9\89""#),
        [65, 66, 8, 9, 8, 9, 73]
    );
    assert_eq!(
        text(r#".ascii "\a\b\e\f\n\r\t\v""#),
        [b'a', 8, b'e', 12, 10, 13, 9, 11]
    );
    assert_eq!(text(r".byte '\a,'\e,'\v"), b"aev");
}

#[test]
fn gas_print_is_binary_safe_and_does_not_emit_section_bytes() {
    let asm = assemble(
        r#"
        .print "a\nb"
        .byte 11
        .if 0
        .print "no"
        .abort
        .endif
        .macro say arg
        .print "\arg"
        .endm
        say hello
        .print "\377"
    "#,
    );
    assert_eq!(asm.print_output(), b"a\nb\nhello\n\xff\n");
    assert!(asm.diags.is_empty());
    assert_eq!(section(&asm, ".text"), [11]);
    for directive in [".print", ".warning", ".error"] {
        let e = errors(&format!("{directive} 12"));
        assert!(e.contains("double-quoted"), "{e}");
        let e = errors(&format!("{directive} \"a\\0b\""));
        assert!(e.contains("NUL"), "{e}");
    }
}

#[test]
fn gas_end_stops_one_input_and_abort_stops_the_whole_assembly() {
    assert_eq!(text(".byte 1\n.end\n.not_a_directive\n.byte 2"), [1]);
    assert_eq!(text(".if 0\n.end\n.endif\n.byte 5"), [5]);
    assert_eq!(text(".rept 2\n.byte 3\n.end\n.endr\n.byte 4"), [3]);
    let mut asm = rsasm::assembler::Assembler::new(
        rsasm::arch::lookup("x86-64").unwrap(),
        rsasm::assembler::Options::new(),
    );
    asm.assemble_str("a.s", ".macro stop\n.end\n.endm\nstop\n.byte 1");
    asm.assemble_str("b.s", ".byte 2");
    assert!(asm.finish());
    assert_eq!(section(&asm, ".text"), [2]);
    let mut asm = rsasm::assembler::Assembler::new(
        rsasm::arch::lookup("x86-64").unwrap(),
        rsasm::assembler::Options::new(),
    );
    asm.assemble_str("a.s", ".abort\n.print \"ignored\"");
    asm.assemble_str("b.s", ".print \"also ignored\"");
    assert!(!asm.finish());
    assert_eq!(asm.diags.error_count(), 1);
    assert!(asm.diags.render(&asm.sm, false).contains(".abort"));
    assert!(asm.print_output().is_empty());
}

#[test]
fn gas_fail_threshold_and_deferred_diagnostics() {
    assert!(errors(".fail 500-1").contains(".fail 499"));
    let asm = assemble(".fail 2*250");
    assert!(!asm.diags.has_errors());
    assert!(asm.diags.render(&asm.sm, false).contains(".fail 500"));
    let asm = assemble(
        "
        .warnif end-start < 16
        .errif end-start >= 16
        .warnif 0
        start:
        .uleb128 end-start
        end:
        .errif end-. != 0
    ",
    );
    let diags = asm.diags.render(&asm.sm, false);
    assert_eq!(asm.diags.len(), 1, "{diags}");
    assert!(
        diags.contains(".warnif expression evaluates to true"),
        "{diags}"
    );
    assert!(diags.contains("test.s:2:"), "{diags}");
    assert!(!asm.diags.has_errors());
    assert_eq!(section(&asm, ".text"), [1]);
    let e = errors(".errif target-1f > 0\n1: .byte 0\ntarget:");
    assert!(e.contains(".errif expression evaluates to true"), "{e}");
    let asm = assemble(".errif unresolved");
    assert!(!asm.diags.has_errors());
    assert!(asm.diags.render(&asm.sm, false).contains("constant"));
    assert!(
        asm.symbols
            .iter()
            .all(|(_, sym)| asm.interner.get(sym.name) != "unresolved")
    );
}

#[test]
fn eqv_snapshots_assignments_and_aliases_at_each_use() {
    let src = "
        .set n,1
        .eqv triple,3*n
        plus == triple+1
        .set saved,plus
        .byte triple,plus
        .set n,2
        .if plus == 7
        .byte triple,plus,saved
        .else
        .err
        .endif
        .set n,3
        .byte triple,plus
    ";
    assert_eq!(text(src), [3, 4, 6, 7, 4, 9, 10]);
    let src = "
        .eqv x,y
        .eqv y,n
        n = 4
        mov $x,%eax
        n = 8
        mov $x,%eax
    ";
    assert_eq!(text(src), text("mov $4,%eax\nmov $8,%eax"));
}

#[test]
fn eqv_location_counters_follow_individual_values() {
    let asm = assemble(
        "
        start:
        y = . - start
        z == . - start
        .byte 1,2,z,z
        .byte y,z
        .eqv next, z+1
        .byte next,z
    ",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [1, 2, 2, 3, 0, 5, 7, 7]);
    let name = asm.interner.lookup("z").unwrap();
    let id = asm.symbols.lookup(name).unwrap();
    assert_eq!(asm.symbol_number(id), Some(8));
}

#[test]
fn eqv_is_protected_and_reports_cycles() {
    for src in [
        ".eqv n, 1\n.set n, 2",
        "n == 1\nn = 2",
        "n = 1\nn == 2",
        ".eqv n, 1\n.eqv n, 2",
        ".eqv n, 1\nn:",
    ] {
        let e = errors(src);
        assert!(e.contains("already defined"), "{src}: {e}");
    }
    assert!(errors(".eqv n, m\nm == n+1\n.byte m").contains("circular"));
    assert!(errors(".eqv x 1").contains("after the symbol name"));
}

#[test]
fn gas_checks_label_distances_only_when_fixed_before_layout() {
    let source = "
        a:
        .eqv here,.-a
        .long 0
        b:
        .set len,b-a
        .if b-a == 4 && b > a && len == 4 && here == 4
        .byte 1
        .endif
        .if . - (a+1) == 4
        .byte 2
        .endif
        1: .byte 3
        .ifgt . - 1b
        .byte 4
        .endif
        .rept b-a-2
        .byte 5
        .endr
    ";
    assert_eq!(text(source), [0, 0, 0, 0, 1, 2, 3, 4, 5, 5]);
    for between in [".align 8", "jmp b", ".data"] {
        let e = errors(&format!("a: .byte 0\n{between}\nb:\n.if b-a\n.endif"));
        assert!(e.contains("absolute"), "{between}: {e}");
    }
}
