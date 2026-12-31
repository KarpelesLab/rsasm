//! DEC MACRO-11 Language Reference Manual AA-KX10A-TC, May 1988.
#![cfg(feature = "retro")]
mod common;

use common::*;
use rsasm::lexer::Dialect::{self, Macro11};
use rsasm::symbol::Binding;

fn assemble(s: &str) -> Vec<u8> {
    text_dialect("pdp11", Macro11, s)
}

fn words(s: &str, expected: &[u16]) {
    assert_eq!(
        assemble(s),
        expected
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect::<Vec<_>>(),
        "{s}"
    );
}

#[test]
fn explicit_dialect_keeps_the_pdp11_default() {
    assert_eq!(Dialect::from_name("MACRO-11"), Some(Macro11));
    assert_eq!(Dialect::from_name("macro11"), Some(Macro11));
    assert_eq!(text_for("pdp11", ".word 10\n"), [10, 0]);
    words(".WORD 10", &[8]);
    assert!(errors_dialect("spc700", Macro11, "").contains("requires the PDP-11 backend"));
}

#[test]
fn numbers_and_precedence() {
    // §3.9 and §6.4.1
    words(
        ".word 1+2*3,1+<2*3>,^C2,5!2&3,10,10.,^D 10,^B101,^X0ff\n\
            .radix 10\n.word 10,^O<10+^D10>,9\n\
            .radix 16\n.word 10,0ff,12.,^B<10+10>+10\n\
            .radix 2\n.word 100\n.radix\n.word 100\n",
        &[
            9, 7, 65533, 3, 8, 10, 10, 5, 255, 10, 18, 9, 16, 255, 12, 20, 4, 64,
        ],
    );
}

#[test]
fn direct_assignments_and_visibility() {
    let src = "START:: .word .\nOffset==: START+2\nX=5\n.word X\nX=X+1\n.word X,offseT,StraNgEr\nstrang: halt";
    words(src, &[0, 5, 6, 2, 10, 0]);
    let asm = assemble_flat_dialect("pdp11", Macro11, src, 0);
    for name in ["START", "OFFSET"] {
        let id = asm
            .symbols
            .lookup(asm.interner.lookup(name).unwrap())
            .unwrap();
        assert_eq!(asm.symbols.get(id).binding, Binding::Global);
    }
    assert!(errors_dialect("pdp11", Macro11, "MAX=:1\nMAX=2").contains("already defined"));
}

#[test]
fn local_symbol_blocks_and_decimal_suffixes() {
    words(
        ".title loops\nOne: BR 99$\nx=0\n99$: br 99$\nTwo: 99$: BR 99$\n\
          .ENABL LSB\nBR 99$\nThree: NOP\n99$: HALT\n.DSABL LSB\n\
          Four: 99$: BR 99$\n.end one\ninvalid @@@",
        &[0o400, 0o777, 0o777, 0o401, 0o240, 0, 0o777],
    );
}

#[test]
fn register_aliases_and_address_modes() {
    words(
        "src=%1\ndst=R2\nx=3\nMOV (%1)+,-(dst)\nADD @4(src),%x+1\nCLR %3+1\nMOV #10,@#177776",
        &[0o012142, 0o067104, 4, 0o005004, 0o012737, 8, 0o177776],
    );
}

#[test]
fn location_counter_lists_and_null_fields() {
    // §6.3.2
    words(
        ".=1500\nSAL=0\n.word 177535,.+4,SAL\n. = . + 2\nLABEL: 100,LABEL\n.word ,5,\n.word",
        &[0o177535, 0o1506, 0, 0, 0o100, 0o1510, 0, 5, 0, 0],
    );
    assert_eq!(
        assemble(".byte ,,,\n.byte\n.byte 1,,3"),
        [0, 0, 0, 0, 0, 1, 0, 3]
    );
}

#[test]
fn ascii_rad50_and_special_codes() {
    // §6.3.3 through §6.3.7, including delimiters that usually mean comments.
    words(
        ".word \"AB,'A,';,^RABC,^RAB,^R\n.rad50 /ABC/ /AB/<35>\n.rad50 /ABCD/",
        &[
            0o41101, 65, 59, 0o3223, 0o3220, 0, 0o3223, 0o3255, 0o3223, 6400,
        ],
    );
    assert_eq!(
        assemble(
            "CR=15\n.ASCII /abc; d/!a,b!<cr><12> ; ignored\n\
           .ASCIZ <1+2>~<20>~/end/\n.DSABL LC\n.ASCII /abc/\n.ENABL LC\n.ASCII /abc/"
        ),
        b"abc; da,b\r\n\x03<20>end\0ABCabc"
    );
    assert_eq!(assemble(".ASCII ;ABC;/DEF/"), b"ABCDEF");
}

#[test]
fn packed_decimal_signs_and_digit_count() {
    // Figure 6-6
    assert_eq!(
        assemble(
            ".packed 0\n.packed +0\n.packed -0\n.packed 12\n.packed -1234567890,LEN\n.byte Len"
        ),
        [
            0x0f, 0x0c, 0x0d, 0x01, 0x2f, 0x01, 0x23, 0x45, 0x67, 0x89, 0x0d, 10
        ]
    );
}

#[test]
fn block_sizes_and_location_parity() {
    assert_eq!(
        assemble(
            ".byte 1\n.even\n.even\n.byte 2\n.odd\n.odd\n.byte 3\n.odd\n.byte 4\n\
            .blkw\n.blkb\n.blkb 2\n.byte 5"
        ),
        [1, 0, 2, 3, 0, 4, 0, 0, 0, 0, 0, 5]
    );
}

#[test]
fn errors_have_source_positions() {
    for input in [
        ".word 8",
        ".word 200000",
        ".word ^B2",
        ".word ^X",
        ".radix 3",
        ".word <1+2",
        ".byte '",
        ".word \"A",
        ".ascii /unterminated",
        ".ascii <400>",
        ".rad50 /?/",
        " .rad50 <50>",
        ".packed +12A",
        ".blkb -1",
        ".blkw later\nlater=2",
        ".odd 1",
        "0$: NOP",
        "65536$: HALT",
        "MOV %10,R0",
        "R0=%7",
        "foo: .word ☀",
    ] {
        let err = errors_dialect("pdp11", Macro11, input);
        assert!(err.contains("test.s:1"), "{input}: {err}");
    }
}

#[test]
fn signed_word_arithmetic() {
    words(
        ".word 177777+1,177776/2,^C177777,177777*2,100000/-1",
        &[0, 65535, 0, 65534, 0x8000],
    );
}

#[test]
fn forced_absolute_and_undefined_locals() {
    words(
        ".enabl AMA\nMOV dest,R0\n.dsabl AMA\nMOV dest,r1\ndest: HALT",
        &[0o013700, 8, 0o016701, 0, 0],
    );
    let err = errors_dialect("pdp11", Macro11, "BR 17$\nnext: 17$: HALT");
    assert!(err.contains("undefined local label `17$`"), "{err}");
}

#[test]
fn implicit_word_and_repeat_count() {
    words(
        "First: .word 5\nFirst\n.rept 10\n.byte 7\n.endr\n",
        &[5, 0, 0x707, 0x707, 0x707, 0x707],
    );
}

#[test]
fn repeated_and_nested_conditional_branches() {
    words(
        "A=1\n.IF DF A\n.IF DF B\n.bad syntax\n.IFF\n.word 1\n.IFT\n.word 8\n.IFTF\n.word 2\n.ENDC\n\
            .IFF\n.IF EQ junk+?\n.IFTF\n.word 8\n.ENDC\n.IFT\n.word 3\n.ENDC\n\
            .IF NDF B\n.word 4\n.ENDC\n.IF DF A & R0 ! UNDEF\n.word 5\n.ENDC\n",
        &[1, 2, 3, 4, 5],
    );
}

#[test]
fn immediate_and_text_conditions() {
    words(
        ".IIF EQ,0, .word 1\n.IIF LE,-2,.word 2\n.IIF GT 0, invalid '?\n.IIF LT 177777,.word 3\n\
           .IIF GE,0,.word 4\n.IIF NE,1,.word 5\n.IIF B <>, .word 6\n.IIF NB ^/A,B/, .word 7\n\
           .iif idn <Hi,A>,^!hi,a!, .word 10\n.enabl LCM\n.iif dif <a>,<A>,.word 11\n\
           .iif p1,.word 12\n.iif p2,.word 13\n.iif eq,1-1,.iif ne,1, .word 14",
        &[1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12],
    );
    for s in [
        ".ift",
        ".if df,1\n.endc",
        ".iif eq,0",
        ".iif bad,2,halt",
        ".if idn <a>,<b\n.endc",
    ] {
        errors_dialect("pdp11", Macro11, s);
    }
}

#[test]
fn macro_arguments_locals_and_early_exit() {
    words(
        r#"
        .MACRO alpha a,?b,step=5
        TST A
        BEQ B
        ADD #step,A
B:
        .ENDM alpha
        .macro maybe arg
        .NARG N
        .IF EQ N
        .MEXIT
        .ENDC
        .WORD Arg
        .endm
        alpha R1
        alpha R2,step=7
        Maybe
        maybe 4
        .mdelete maybe
        .macro maybe
        .word 1
        .endm
        maybe
    "#,
        &[
            0o005701, 0o001402, 0o062701, 5, 0o005702, 0o001402, 0o062702, 7, 4, 1,
        ],
    );
}

#[test]
fn macro_modes_numeric_substitution_and_concatenation() {
    words(
        r#"
        .macro def a,b
A'B:    .word 4
        .endm
        .macro emit ptr,v=2
        .ntype MODE,ptr
        .narg N
        .word MODE,N,v
        .endm
        c=10
        DEF X,\C
        DEF X,\C+1
        .word X10,X11
        emit (R2)+,v=3
        emit @4(r1)
        emit #7
    "#,
        &[4, 4, 0, 2, 0o22, 1, 3, 0o71, 1, 2, 0o27, 1, 2],
    );
}

#[test]
fn delimited_arguments_and_repeats() {
    assert_eq!(
        assemble(
            r#"
        .MACRO out text
        .nchr count,<text>
        .byte count
        .ascii /text/
        .endm
        out <A, B>
        out ^!C;D!
        .irp number,<1,2,3>
        .byte number
        .endr
        .irpc c,<ABC>
        .byte ''c
        .endr
        .rept 2
        .irp N,<5 6>
        .byte n
        .endr
        .endr
    "#
        ),
        b"\x04A, B\x03C;D\x01\x02\x03ABC\x05\x06\x05\x06"
    );
}

#[test]
fn malformed_macros_report_errors() {
    for src in [
        ".macro outer a,A\n.endm",
        ".macro xxx a\n.endm\nxxx 1,2",
        ".macro foo a\n.endm\nfoo <unclosed",
        ".narg X",
        ".ntype typ,r1",
        ".nchr n,<a",
        ".irp v,<1\n.endr",
        ".mcall missing",
        ".error 1 ; deliberate",
    ] {
        errors_dialect("pdp11", Macro11, src);
    }
}

#[test]
fn program_sections_keep_their_counters() {
    let src = ".word 1\n.psect code,ro,i,rel,con\n.one: .word 2\n.save\n.psect buf,d,rw,gbl\n\
             data: .byte 3\n.restore\n.word .one,data\n.psect buf\n.byte 4\n.csect\n.word 5";
    let asm = assemble_flat_dialect("pdp11", Macro11, src, 0);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [1, 0, 5, 0]);
    assert_eq!(section(&asm, "CODE"), [2, 0, 4, 0, 10, 0]);
    assert_eq!(section(&asm, "BUF"), [3, 4]);
    assert!(asm.sections[1].flags.exec && !asm.sections[1].flags.write);
    assert!(asm.sections[2].flags.write && !asm.sections[2].flags.exec);
}

#[test]
fn absolute_origin_and_image_limits() {
    let src = ".ASECT\n.=1000\nfirst: .limit\n.word first\n.psect data,D\n.byte 5\n.end first";
    let asm = assemble_flat_dialect("pdp11", Macro11, src, 0);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".ABS."), [0, 2, 8, 2, 0, 2]);
    assert_eq!(section(&asm, "DATA"), [5]);
    assert_eq!(asm.sections[1].addr, 0o1000);
    for input in [
        ".restore",
        ".psect a,ro,rw",
        ".psect x,bad",
        ".psect x,d\n.psect x,i",
        ".save\n.word 1\n.restore",
        ".limit",
        ".if eq 0\n.end\n.endc",
        ".end 1,2",
    ] {
        errors_dialect("pdp11", Macro11, input);
    }
}

#[test]
fn decimal_fp11_constants_and_mode_controls() {
    // §6.4.2.3. Unary negation before ^F negates the encoded word.
    words(
        "ldf #8,f0\nldf #1.5,f1\nldf #1.00390625,f2\nldf #^o40200,f3\n\
           mov #^F-1.0,r0\nmov #-^f1.0,r0\n.enabl fpt\nldf #1.00390625,AC2\n\
           .word ^F1.00390625\n.dsabl fpt\n.word ^F1.99609375,^f.3e1,^f300e-2",
        &[
            0o172427, 0o41000, 0o172527, 0o40300, 0o172627, 0o40201, 0o172727, 0o40200, 0o012700,
            0o140200, 0o012700, 0o137600, 0o172627, 0o40200, 0o40200, 0o40400, 0o40500, 0o40500,
        ],
    );
}

#[test]
fn decimal_storage_keeps_low_bits_beyond_ieee_double() {
    // The first D value is halfway between adjacent numbers at 1.0.
    let midpoint = "1.00000000000000001387778780781445675529539585113525390625";
    let src = format!(
        ".flt4 {midpoint},0.1,3.1415926535897932384626433\n\
                .flt2 -0,1.000000059604644775390625,-.1\n\
                .enabl fpt\n.flt4 {midpoint}\n.flt2 1.000000059604644775390625\n"
    );
    words(
        &src,
        &[
            0x4080, 0, 0, 1, 0x3ecc, 0xcccc, 0xcccc, 0xcccd, 0x4149, 0x0fda, 0xa221, 0x68c2, 0, 0,
            0x4080, 1, 0xbecc, 0xcccd, 0x4080, 0, 0, 0, 0x4080, 0,
        ],
    );
}

#[test]
fn fp11_literals_require_finite_decimals_within_range() {
    for src in [
        ".flt2 1E-40",
        ".flt4 1E39",
        ".flt4 <1>",
        ".flt2 1,",
        ".flt4 NaN",
        ".word ^F",
        ".word ^F+.",
        "ldf #1.0+2,F2",
        "ldf #1.7e38,AC1",
        "ldf #1e-1000,f3",
    ] {
        errors_dialect("pdp11", Macro11, src);
    }
    words(
        ".word ^F2.938735877055719e-39,^F1.6947656946257664e38",
        &[0x0080, 0x7fff],
    );
}

#[test]
fn register_control_and_explicit_global_declarations() {
    words(
        ".dsabl reg\nR0=%3\nmov r0,%1\n.enabl reg\nmov r0,%1\n.word SP,PC\n\
          .iif df SP .word 4\nF0=%0\nF1=%1\nldf F0,F1",
        &[0o010301, 0o010001, 6, 7, 4, 0o172500],
    );
    let s = ".dsabl gbl\nmov #EXT,r1\n.globl EXT\n";
    let options = rsasm::assembler::Options::new()
        .with_dialect(Macro11)
        .with_format(rsasm::output::Format::Vobj);
    let mut asm = rsasm::assembler::Assembler::new(rsasm::arch::lookup("pdp11").unwrap(), options);
    asm.assemble_str("test.mac", s);
    asm.finish();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert!(errors_dialect("pdp11", Macro11, ".dsabl gbl\n.word x").contains(".DSABL GBL"));
}

#[test]
fn delimited_comment_blocks() {
    words(
        ".REM &\n.bad instruction\n.END\n&\n.word 1\n.macro build\n.rem !\n.endm\n!\n.word 2\n.endm\nbuild\n.rem /abc/\n.word 3",
        &[1, 2, 3],
    );
    assert!(errors_dialect("pdp11", Macro11, ".rem #\nignored").contains("unterminated .REM"));
}

#[test]
fn explicit_even_before_word_or_instruction() {
    for src in [".byte 1\n.word 2", ".odd\nnop", ".byte 1\n.flt2 1"] {
        assert!(
            errors_dialect("pdp11", Macro11, src).contains("odd address"),
            "{src}"
        );
    }
    assert_eq!(
        assemble(".=1001\n.even\nstart: br start\n.word start"),
        [0, 255, 1, 2, 2]
    );
    assert_eq!(assemble(".byte 1\n.even\nnop"), [1, 0, 0xa0, 0]);
}

#[test]
fn address_and_assignment_boundaries() {
    assert_eq!(assemble(".=177776\n.word 1"), [1, 0]);
    let asm = assemble_flat_dialect("pdp11", Macro11, ".=177776\n.word 1,2", 0);
    assert!(asm.diags.render(&asm.sm, false).contains("16-bit PDP-11"));
    for src in ["N==NEXT\nNEXT=3", "SP: halt", ".blkw 32769."] {
        errors_dialect("pdp11", Macro11, src);
    }
}

#[test]
fn address_arithmetic_preserves_the_high_bit() {
    words(".=177776+0\n.word .", &[65534]);
    words(".=^C3\n.word .,.", &[65532, 65534]);
}

#[test]
fn nested_includes_share_radix_and_source_directory() {
    use rsasm::assembler::{Assembler, Options};
    let dir = std::env::temp_dir().join(format!("rsasm-macro11-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib/outer.MAC"), ".include /inner/\n.word 10\n").unwrap();
    std::fs::write(dir.join("lib/inner.mac"), ".radix 10\n.word 13\n").unwrap();
    std::fs::write(dir.join("loop.mac"), ".include /loop/\n").unwrap();
    let run = |src: &str| {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("pdp11").unwrap(),
            Options::new().with_dialect(Macro11).with_relocatable(false),
        );
        asm.assemble_str(&dir.join("main.mac").to_string_lossy(), src);
        asm.finish();
        asm
    };
    let asm = run(".cross\n.include ?lib/outer?\n.word 14\n.nocross");
    let nested = run(".include /loop/");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [13, 0, 10, 0, 14, 0]);
    assert!(
        nested
            .diags
            .render(&nested.sm, false)
            .contains("nested too deeply")
    );
}
