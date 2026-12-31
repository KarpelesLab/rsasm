//! RL78 source in the syntax of Renesas CC-RL.
//!
//! No Renesas assembler is available to compare against, so the syntax
//! follows the *CC-RL Compiler User's Manual*, R20UT3123EJ0115, and every
//! encoding comes from GNU as: each program in `PAIRS` is a pair in
//! `tools/xas-diff/rl78-ccrl-pairs.txt`, where it sits beside a GNU-syntax
//! program meaning the same thing, and the expected bytes are what
//! `rl78-elf-as` (GNU binutils 2.47) made of that GNU half.
//! `tools/xas-diff/run.sh rl78-ccrl` checks the pairing again.

#![cfg(feature = "rl78")]

mod common;
use common::*;
use rsasm::lexer::Dialect::CcRl;
use rsasm::section::SectionId;

/// The first section's bytes of a relocatable assembly, or the diagnostics.
fn ccrl(src: &str) -> Result<String, String> {
    let asm = assemble_dialect("rl78", CcRl, src);
    if asm.diags.has_errors() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    Ok(hex(&asm.section_bytes(SectionId(0))))
}

#[track_caller]
fn fails(src: &str, needle: &str) {
    match ccrl(src) {
        Ok(bytes) => panic!("expected an error mentioning `{needle}`, got {bytes}\nsource:\n{src}"),
        Err(e) => assert!(
            e.contains(needle),
            "`{needle}` not in:\n{e}\nsource:\n{src}"
        ),
    }
}

/// (what the pair shows, CC-RL source, the GNU half's bytes from GNU as)
const PAIRS: &[(&str, &str, &str)] = &[
    (
        "comments: `;` anywhere, `#` at the start of a line",
        "# a comment line\n\t.CSEG\tTEXT\nSTART:\tMOV\tA, #1\t\t; trailing comment\n\t# indented comment\n\tNOP\n",
        "51 01 00",
    ),
    (
        "numbers: prefix, suffix and leading-zero octal",
        "\t.DB\t0x1F, 0X1F, 1FH, 0FFh, 0b101, 101B, 074, 74O, 128, 0\n",
        "1f 1f 1f ff 05 05 3c 3c 80 00",
    ),
    (
        "character constants and strings with escapes",
        "\t.DB\t'A', ' ', '\\n', '\\'', \"AB\", \"\\x41\\101\\\\\", \"q\"\"q\"\n",
        "41 20 0a 27 41 42 41 41 5c 71 22 71",
    ),
    (
        "operator precedence: shifts bind like `*`, `+` binds tighter than `&`",
        "\t.DB\t1 + 2 << 1, 2 & 1 + 1, 6 | 1 ^ 3, 2 * 0x0F - 0x0B & 0x0A | 0x0F, 5+8-6*2/4\n",
        "05 02 04 0f 0a",
    ),
    (
        "relational and logical operators yield 0 or 1",
        "\t.DB\t1 == 1, 1 != 1, 2 > 1, 2 >= 3, 1 < 2, 3 <= 2, 1 && 0, 1 || 0, 256 % 50\n",
        "01 00 01 00 01 00 00 01 06",
    ),
    (
        "`>>` shifts the 32-bit value, and past 31 gives 0",
        "\t.DB4\t0xFFFFFFFF >> 4, 1 >> 32\n\t.DB\t0x01AF >> 5\n",
        "ff ff ff 0f 00 00 00 00 0d",
    ),
    (
        "byte and word separators, with and without parentheses",
        "\t.DB\tHIGH(0x1234), LOW(0x1234), HIGH 0x0FFFF, LOW(~3)\n\t.DB2\tHIGHW(0x12345678), LOWW(0x12345678), LOWW 0x12345678 + 1\n",
        "12 34 ff fc 34 12 78 56 79 56",
    ),
    (
        "separators in instruction operands",
        "\tMOVW\tAX, #HIGHW(0x12345678)\n\tMOVW\tBC, #LOWW(0x12345678)\n\tMOV\tA, #LOW(0x1234)\n\tMOV\tA, #HIGH(0x1234)\n",
        "30 34 12 32 78 56 51 34 51 12",
    ),
    (
        ".EQU and .SET",
        "SYM1\t.EQU\t0x10\nCNT\t.SET\t1\n\tMOV\tA, #SYM1\n\tMOV\tA, #CNT\nCNT\t.SET\tCNT + 1\n\tMOV\tA, #CNT\n",
        "51 10 51 01 51 02",
    ),
    (
        "data directives of every width",
        "LABEL:\t.DB\t10, \"ABC\"\n\t.DB2\t0x1234\n\t.DB4\t0x12345678\n\t.DB8\t0x1234567890ABCDEF\n",
        "0a 41 42 43 34 12 78 56 34 12 ef cd ab 90 78 56 34 12",
    ),
    (
        ".DS reserves zeroed bytes",
        "\t.DB\t1\n\t.DS\t3\n\t.DB\t2\n",
        "01 00 00 00 02",
    ),
    (
        ".ALIGN pads with zeros",
        "\t.DB\t1\n\t.ALIGN\t4\n\t.DB\t2\n\t.ALIGN\t2\n\t.DB\t3\n",
        "01 00 00 00 02 00 03 00",
    ),
    (
        ".OFFSET moves to an offset from the section start",
        "\t.DB\t1\n\t.OFFSET\t4\n\t.DB\t2\n",
        "01 00 00 00 02",
    ),
    (
        "$IF, $ELSEIF, $ELSE and $ENDIF",
        "SW\t.SET\t2\n$IF SW == 1\n\t.DB\t1\n$ELSEIF SW == 2\n\t.DB\t2\n$ELSE\n\t.DB\t3\n$ENDIF\n $ IFN SW\n\t.DB\t4\n $ ELSEIFN SW - 2\n\t.DB\t5\n $ ENDIF\n",
        "02 05",
    ),
    (
        "$IFDEF and $IFNDEF, nested inside a false branch",
        "DEFINED\t.EQU\t1\n$IFDEF DEFINED\n\t.DB\t1\n$ENDIF\n$IFNDEF DEFINED\n\t.DB\t2\n$IF 1\n\t.DB\t3\n$ENDIF\n$ELSE\n\t.DB\t4\n$ENDIF\n",
        "01 04",
    ),
    (
        ".MACRO with parameters, and `?` concatenation",
        "LAB5\t.EQU\t0x55\nADMAC\t.MACRO\tPARA1, PARA2\n\tMOV\tA, #PARA1\n\tADD\tA, #PARA2\n\t.DB\tLAB?PARA1\n\t.ENDM\n\tADMAC\t5, 0x20\n",
        "51 05 0c 20 55",
    ),
    (
        "a parameter is a whole word, and strings and comments are left alone",
        "X\t.MACRO\tA1\n\t.DB\tA1, \"A1\"\t; A1\n\t.DB\tA12\n\t.ENDM\nA12\t.EQU\t9\n\tX\t7\n",
        "07 41 31 09",
    ),
    (
        ".LOCAL gives each expansion its own label",
        "M1\t.MACRO\tPAR\n\t.LOCAL\tAA, BB\nAA:\t.DB\tPAR\n\tBR\t$AA\nBB:\t.DB\tBB - AA\n\t.ENDM\n\tM1\t1\n\tM1\t2\n",
        "01 ef fd 03 02 ef fd 03",
    ),
    (
        ".REPT and .IRP end with .ENDM, and nest in a macro",
        "\t.REPT\t2 + 1\n\tINC\tB\n\t.ENDM\n\t.IRP\tPAR 0x10, 0x20\n\tADD\tA, #PAR\n\t.ENDM\nTWICE\t.MACRO\tV\n\t.REPT\t2\n\t.DB\tV\n\t.ENDM\n\t.ENDM\n\tTWICE\t7\n",
        "83 83 83 0c 10 0c 20 07 07",
    ),
    (
        ".EXITM leaves the innermost repeat",
        "\t.REPT\t3\n\t.REPT\t2\n\tINC\tB\n\t.EXITM\n\t.ENDM\n\tDEC\tC\n\t.ENDM\n",
        "83 92 83 92 83 92",
    ),
    (
        "[DE] and [HL] stand for a zero displacement where the manual lists it",
        "\tMOV\t[DE], #1\n\tMOV\t[HL], #2\n\tMOV\tES:[DE], #3\n\tMOVS\t[HL], X\n\tCMPS\tX, [HL]\n\tADDW\tAX, [HL]\n\tSUBW\tAX, ES:[HL]\n\tCMPW\tAX, [HL]\n\tINC\t[HL]\n\tDEC\tES:[HL]\n\tINCW\t[HL]\n\tDECW\t[HL]\n",
        "ca 00 01 cc 00 02 11 ca 00 03 61 ce 00 61 de 00 61 09 00 11 61 29 00 61 49 00 61 59 00 11 61 69 00 61 79 00 61 89 00",
    ),
    (
        "operand sigils: #, !, !!, $, $!, ES: and bit positions",
        "\t.CSEG\tTEXT\nTOP:\tMOV\tA, !0xFE00\n\tMOV\tES:!0x1234, A\n\tMOV\tA, 0xFFE30\n\tMOVW\tAX, 0xFFF90\n\tBR\t!!0x12345\n\tCALL\t!0x1000\n\tBR\t$TOP\n\tBR\t$!TOP\n\tSET1\t0xFFE20.3\n\tCLR1\tA.5\n\tMOV1\tCY, [HL].2\n\tBT\t0xFFE21.0, $TOP\n\tMOV\tA, [HL+B]\n\tMOV\tA, 0x1234[B]\n\tMOV\tA, ES:0x1234[BC]\n",
        "8f 00 fe 11 9f 34 12 8d 30 ae 90 ec 45 23 01 fd 00 10 ef ec ee e9 ff 71 32 20 71 db 71 a4 31 02 21 de 61 c9 09 34 12 11 49 34 12",
    ),
    (
        "symbols may contain @ and $",
        "A@B\t.EQU\t3\nC$D\t.EQU\t4\n@E:\t.DB\tA@B, C$D\n",
        "03 04",
    ),
    (
        "the manual's own examples from the operator sections",
        "\tMOV\tA, #2 * 3\n\tMOV\tA, #250 / 50\n\tMOV\tA, #256 % 50\n\tMOV\tA, #LOW(~3)\n\tMOV\tA, #0x6FA & 0x0F\n\tMOV\tA, #0x0A | 0b1101\n\tMOV\tA, #0x9A ^ 0x9D\n\tMOVW\tAX, #0x01AF >> 5\n\tMOV\tA, #0x21 << 2\n\tMOV\tA, #(4 + 3) * 2\n",
        "51 06 51 05 51 06 51 fc 51 0a 51 0f 51 07 30 0d 00 51 84 51 0e",
    ),
    (
        "CC-RL bit symbols, PSW, position expressions and selectors",
        "PORT .EQU 0xFFE20\nREADY .EQU PORT.3\nIEBIT .EQU PSW.7\n SET1 READY\n CLR1 IEBIT\n MOVW AX,#BITPOS(READY)\n MOVW AX,#LOWW(DATAPOS(READY))\n SET1 1 + 0xFFE30.3\n SET1 0xFFE40.4 + 2\n",
        "71 32 20 71 7b fa 30 03 00 30 20 fe 71 32 31 71 62 40",
    ),
];

#[test]
fn programs_match_their_gnu_equivalents() {
    let mut failures = Vec::new();
    for (name, src, want) in PAIRS {
        let got = ccrl(src).unwrap_or_else(|e| e);
        if got != *want {
            failures.push(format!("{name}\n  want: {want}\n   got: {got}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// ---- sections (R20UT3123EJ0115 §5.2.2, pages 485-500) ---------------------

fn sections(src: &str) -> Vec<(String, bool, bool, u64)> {
    let asm = assemble_dialect("rl78", CcRl, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm.sections
        .iter()
        .filter(|s| s.size > 0 || asm.interner.get(s.name) != ".text")
        .map(|s| {
            (
                asm.interner.get(s.name).to_string(),
                s.flags.exec,
                s.kind == rsasm::section::SectionKind::Nobits,
                s.align,
            )
        })
        .collect()
}

#[test]
fn segment_directives_name_sections_after_their_attribute() {
    let got = sections(
        " .CSEG TEXTF\n NOP\n .DSEG SBSS\n .DS 2\n .DSEG\n .DB 1\nCODE .CSEG\n NOP\n .CSEG CONST\n .DB 1\n",
    );
    let names: Vec<&str> = got.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, [".textf", ".sbss", ".data", "CODE", ".const"]);
    // `.sbss` holds no file data; `.const` is not code; the data attributes
    // align to 2 (Table 5.17, page 493).
    assert!(got[1].2);
    assert!(!got[4].1);
    assert_eq!(got[2].3, 2);
}

#[test]
fn section_directive_takes_a_name_attribute_and_alignment() {
    let got = sections(" .SECTION \"dat\", DATA, ALIGN=1\n .DB 1\n .SECTION .text, TEXT\n NOP\n");
    let dat = got
        .iter()
        .find(|s| s.0 == "dat")
        .expect("a section called `dat`");
    assert_eq!(dat.3, 1);
    assert!(!dat.1 && !dat.2);
}

#[test]
fn absolute_sections_get_the_manual_s_names() {
    // "name" + "_AT" + the address in uppercase hex (pages 486 and 498).
    let got = sections(
        "EX .CSEG AT 0x00200\n .DS 2\n .DSEG DATA_AT 0xff000\n .DS 1\n .ORG 0x12\n .DB 1\n",
    );
    let names: Vec<&str> = got.iter().map(|s| s.0.as_str()).collect();
    assert_eq!(names, ["EX_AT200", ".data_ATFF000", ".data_AT12"]);
}

#[test]
fn a_section_name_keeps_its_attribute() {
    fails(
        " .SECTION X, TEXT\n .SECTION X, DATA\n",
        "different relocation attribute",
    );
}

#[test]
fn attributes_belong_to_their_directive() {
    fails(
        " .DSEG TEXT\n",
        "not a relocation attribute `.DSEG` accepts",
    );
    fails(" .CSEG BOGUS\n", "unknown relocation attribute `BOGUS`");
    fails(" .SECTION X\n", "expected `,` and a relocation attribute");
    fails(" .SECTION X, DATA, ALIGN=4\n", "section alignment 4");
    fails(
        " .SECTION X, TEXT, ALIGN=2\n",
        "cannot be given for a code section",
    );
    fails(" .CSEG AT 0x100000\n", "out of range");
}

// ---- symbols, data and conditionals ----------------------------------------

#[test]
fn set_symbols_are_redefined_and_equ_ones_are_not() {
    assert_eq!(
        ccrl("X .SET 1\n .DB X\nX .SET X + 1\n .DB X\n").unwrap(),
        "01 02"
    );
    fails("X .SET Y\nY .SET 1\n", "must be an absolute value");
    fails("X .EQU 1\nX .EQU 2\n", "symbol `X` is already defined");
}

#[test]
fn public_extern_and_weak_set_the_binding() {
    let asm = assemble_dialect(
        "rl78",
        CcRl,
        " .PUBLIC START\n .EXTERN EXT\n .WEAK W\nSTART: BR !!EXT\nW: RET\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let binding = |n: &str| {
        let id = asm.symbols.lookup(asm.interner.lookup(n).unwrap()).unwrap();
        asm.symbols.get(id).binding
    };
    assert_eq!(binding("START"), rsasm::symbol::Binding::Global);
    assert_eq!(binding("W"), rsasm::symbol::Binding::Weak);
}

#[test]
fn control_instructions_include_files() {
    let dir = std::env::temp_dir().join(format!("rsasm-ccrl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let inc = dir.join("inc.asm");
    let bin = dir.join("data.bin");
    std::fs::write(&inc, " .DB 0x11\n").unwrap();
    std::fs::write(&bin, [0xaa, 0xbb]).unwrap();
    // A quoted file name takes escapes, so a Windows path's backslashes are
    // doubled.
    let src = format!(
        " $INCLUDE ({})\n $BINCLUDE \"{}\"\n",
        inc.display(),
        bin.display().to_string().replace('\\', "\\\\")
    );
    let got = ccrl(&src);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(got.unwrap(), "11 aa bb");
}

#[test]
fn a_false_branch_skips_everything_but_conditionals() {
    assert_eq!(
        ccrl(
            "$IF 0\n .DB 1\n $IF 1\n .DB 2\n $ENDIF\n NOT_AN_INSTRUCTION\n$ELSE\n .DB 3\n$ENDIF\n"
        )
        .unwrap(),
        "03"
    );
}

#[test]
fn ignored_directives_change_no_byte() {
    // `d7` is `rl78-elf-as`'s `ret`.
    assert_eq!(
        ccrl(" .LINE \"a.c\", 3\n .STACK f=2\n $NOWARNING\n $WARNING\n .TYPE f, FUNCTION, 2\nf: RET\n")
            .unwrap(),
        "d7"
    );
}

#[test]
fn macro_argument_count_follows_the_manual() {
    // Extra arguments are only warned about in CC-RL (page 527), and missing
    // ones are empty.
    let src = "M .MACRO A\n .DB 9?A\n .ENDM\n M\n M 1, 2\n";
    let asm = assemble_dialect("rl78", CcRl, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert!(
        asm.diags
            .render(&asm.sm, false)
            .contains("takes 1 argument(s), but 2 were given")
    );
    assert_eq!(hex(&asm.section_bytes(SectionId(0))), "09 5b");
}

#[test]
fn a_bare_word_is_never_a_directive() {
    // `BT` is a branch in CC-RL even though `.BT` is a compiler directive,
    // and `DB` is not `.DB`. The bytes are `rl78-elf-as`'s for
    // `LAB: bt a.0, $LAB`.
    assert_eq!(ccrl("LAB: BT A.0, $LAB\n").unwrap(), "31 03 fd");
    fails(" DB 1\n", "unknown RL78 instruction `db`");
}

// ---- what rsasm refuses, and says why --------------------------------------

#[test]
fn what_elf_cannot_carry_is_refused_with_a_reason() {
    fails(" MOVW AX, #MIRLW(0x1000)\n", "mirror area");
    fails("B .EQU 0xFFE20\n .DB DATAPOS(B)\n", "bit symbol");
    fails(" .BZ !L\n", "compiler output");
    fails(" $MIRROR X\n", "mirror area");
    fails(" .EXITMA\n", "`.EXITMA` is not supported");
}

#[test]
fn selectors_apply_to_the_linked_address() {
    // Link with EXT=0xa12ff and OTHER=0xa0000. rl78-elf-ld (2.47)
    // yields 30 ff 12 32 0a 00 51 ff 51 13 8f ff 12 0a 06 13 00 00 12.
    let src = "
 .EXTERN EXT
 .EXTERN OTHER
 MOVW AX,#LOWW(EXT)
 MOVW BC,#HIGHW(EXT)
 MOV A,#LOW(EXT)
 MOV A,#HIGH(EXT+1)
 MOV A,!LOWW(EXT)
 .DB LOW(HIGHW(EXT))
 .DB4 EXT-OTHER+7
 .DB HIGH(EXT-OTHER)
";
    let asm = assemble_dialect("rl78", CcRl, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let at = |offset| {
        asm.relocs
            .iter()
            .filter(|r| r.offset == offset)
            .map(|r| (r.kind, r.addend))
            .collect::<Vec<_>>()
    };
    // SYM pushes a label or a constant. OPshra, OPand and OPsub
    // operate on the most recently pushed terms before ABS8/ABS16.
    let lo16 = [(0x80, 0), (0x80, 65535), (0x90, 0), (0x43, 0)];
    let high = |shift, mask, write, addend| {
        [
            (0x80, addend),
            (0x80, shift),
            (0x87, 0),
            (0x80, mask),
            (0x90, 0),
            (write, 0),
        ]
    };
    assert_eq!(at(1), lo16);
    assert_eq!(at(4), high(16, 65535, 0x43, 0));
    assert_eq!(at(7), [(0x80, 0), (0x80, 255), (0x90, 0), (0x46, 0)]);
    assert_eq!(at(9), high(8, 255, 0x46, 1));
    assert_eq!(at(11), lo16);
    assert_eq!(at(13), high(16, 255, 0x46, 0));
    assert_eq!(at(14), [(0x80, 7), (0x80, 0), (0x83, 0), (0x41, 0)]);
    assert_eq!(
        at(18),
        [
            (0x80, 0),
            (0x80, 0),
            (0x83, 0),
            (0x80, 8),
            (0x87, 0),
            (0x80, 255),
            (0x90, 0),
            (0x46, 0),
        ]
    );
    assert_eq!(ccrl(" .DB LOW(HIGHW(0xA12FF))\n").unwrap(), "0a");
    fails(" .DB LOWW(EXT)\n", "must be an absolute value");
}

#[test]
fn alignment_must_be_a_power_of_two_and_even() {
    fails(" .ALIGN 3\n", "even number");
    fails(" .ALIGN 6\n", "not a power of two");
}

#[test]
fn block_structure_errors_name_the_problem() {
    fails(" .LOCAL A\n", "only allowed inside a macro");
    fails(" .ENDM\n", "without a matching");
    fails(" .REPT 2\n NOP\n", "unterminated block, expected `.endm`");
    fails(" .REPT -1\n .ENDM\n", "negative");
    fails(" .MACRO A\n .ENDM\n", "needs a name");
}

#[test]
fn prefix_octal_is_the_default_notation() {
    // `08` is only a number in suffix notation, which a program has to choose
    // with `-base_number=suffix`; rsasm reads the default.
    fails(" .DB 08\n", "invalid digit `8` for base-8");
}

/// Malformed CC-RL lines must produce diagnostics, never a panic.
const BAD: &[&str] = &[
    "$",
    "$ ",
    "$IF",
    "$ELSEIFN",
    "$INCLUDE",
    "$INCLUDE (",
    "$INCLUDE ()",
    "$BINCLUDE (nosuchfile)",
    " .CSEG AT",
    " .CSEG AT X",
    " .SECTION",
    " .SECTION ,",
    " .SECTION X,",
    " .SECTION X, DATA,",
    " .SECTION X, DATA, ALIGN",
    " .SECTION X, DATA, ALIGN=",
    " .ORG",
    " .ORG -1",
    " .ALIGN",
    " .ALIGN 0",
    " .DB",
    " .DB ,",
    " .DB \"",
    " .DB2 \"AB\"",
    " .DB HIGH",
    " .DB HIGH(",
    " .DB LOWW HIGHW",
    " .DS",
    " .PUBLIC",
    " .EXTERN 1",
    " .ALIAS",
    " .ALIAS A",
    " .ALIAS A,",
    "X .EQU",
    "X .SET",
    ".MACRO",
    "M .MACRO (",
    "M .MACRO A, A\n .ENDM",
    " .IRP",
    " .IRP X\n .ENDM",
    " .REPT X\n .ENDM",
    "M .MACRO\n .LOCAL\n .ENDM\n M",
    "M .MACRO\n .LOCAL ,\nL?: .ENDM\n M\n M",
    " MOV [DE], #",
    " MOV [HL",
    " INC [",
    " BR $",
    " BR !!",
    " SET1 .3",
    "@",
    "@@:",
    "?",
    "~",
    "'\\",
    "\"\\x",
];

#[test]
fn malformed_lines_never_panic() {
    for src in BAD {
        let _ = ccrl(src);
    }
}

#[test]
fn vector_registers_even_addresses_and_keeps_the_handler_label_free() {
    // CC-RL §5.2.6. With .text at 0x8000, rl78-elf-ld produces 01 80
    // in each section, including the pointer's top bit.
    let src = "
ADDR .SET 0x00020
 .REPT 5
_intfunc .VECTOR ADDR
ADDR .SET ADDR + 2
 .ENDM
 .SECTION .text, TEXT
 NOP
_intfunc:
 RETI
";
    assert_eq!(ccrl(src).unwrap(), "00 61 fc");
    let a = assemble_dialect("rl78", CcRl, src);
    assert_eq!(a.relocs.len(), 5);
    for (r, n) in a.relocs.iter().zip((0x20..=0x28).step_by(2)) {
        let s = a.section(r.section);
        assert_eq!(a.interner.get(s.name), format!(".vect{n:X}"));
        assert_eq!((s.size, s.align), (2, 2));
        assert!(s.flags.alloc && !s.flags.write && !s.flags.exec);
        assert_eq!((r.offset, r.kind, r.addend), (0, 4, 1));
    }
    assert!(ccrl("_f .VECTOR 0\n_f .VECTOR 0x7e\n_f: RETI").is_ok());
    fails("_f .VECTOR 7", "must be even");
    fails("_f .VECTOR 0x80", "must be even");
    fails("_f .VECTOR -2", "must be even");
    fails(" .VECTOR 6", "handler name");
    fails("_f .VECTOR 8\n_g .VECTOR 8", "already exists");
    fails(".vect14 .CSEG\n_f .VECTOR 0x14", "already exists");
}

#[test]
fn section_operators_use_the_final_image_or_linker_script() {
    let src = include_str!("../examples/renesas/bounds.asm");
    let a = assemble_flat_dialect("rl78", CcRl, src, 0x12000);
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        hex(&a.section_bytes(SectionId(0))),
        "10 20 01 00 04 00 00 00 14 20 01 00 14 20 01"
    );
    let obj = assemble_dialect("rl78", CcRl, src);
    assert!(
        !obj.diags.has_errors(),
        "{}",
        obj.diags.render(&obj.sm, false)
    );
    let refs: Vec<_> = obj
        .relocs
        .iter()
        .filter_map(|r| {
            r.symbol
                .map(|id| (r.offset, obj.interner.get(obj.symbols.get(id).name)))
        })
        .collect();
    assert_eq!(
        refs,
        [
            (0, "__start_TBL"),
            (4, "__size_TBL"),
            (8, "__stop_TBL"),
            (12, "__stop_TBL"),
            (14, "__start_TBL")
        ]
    );
    let a = assemble_flat_dialect("rl78", CcRl, " .DB4 STARTOF(missing)", 0);
    assert!(a.diags.render(&a.sm, false).contains("unknown section"));
    fails(" .DB4 STARTOF(.data)+2", "only STARTOF");
    fails(" .DB4 STARTOF(.data)+SIZEOF(.text)", "only STARTOF");
    fails(" .DB4 SIZEOF()", "invalid `SIZEOF`");
    fails(" .DB4 TOPOF P", "invalid `TOPOF`");
}

#[test]
fn bit_sections_pack_bytes_and_resume_at_the_next_bit() {
    let asm = assemble_dialect(
        "rl78",
        CcRl,
        "
 .BSEG
first .DBIT
 .DBIT
 .DBIT
 .DBIT
 .DBIT
 .DBIT
 .DBIT
 .CSEG
 SET1 last
 .BSEG
last .DBIT
next .DBIT
 .CSEG
 .DB BITPOS(first),BITPOS(last),BITPOS(next)
",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(hex(&asm.section_bytes(SectionId(0))), "71 72 00 00 07 00");
    let sec = asm.section(SectionId(1));
    assert_eq!(asm.interner.get(sec.name), ".sbss_bit");
    assert_eq!((sec.size, sec.align), (2, 2));
    for (name, offset) in [("first", 0), ("last", 0), ("next", 1)] {
        let sym = asm
            .symbols
            .lookup(asm.interner.lookup(name).unwrap())
            .unwrap();
        assert_eq!(asm.symbol_target_section(sym), Some((sec.id, offset)));
    }
    let flat = assemble_flat_dialect(
        "rl78",
        CcRl,
        "
 .BSEG
 .DBIT
later .DBIT
 .CSEG
 SET1 later
 MOV A,#BITPOS(later)
",
        0xffe1a,
    );
    assert!(
        !flat.diags.has_errors(),
        "{}",
        flat.diags.render(&flat.sm, false)
    );
    assert_eq!(hex(&flat.section_bytes(SectionId(0))), "71 12 20 51 01");
}

#[test]
fn bit_and_byte_attributes_share_a_section() {
    let src = "
 FLAGS .BSEG BSS_BIT
first .DBIT
 FLAGS .DSEG BSS
 .DS 2
 .SECTION FLAGS,BSS_BIT
second .DBIT
 .BSEG BIT_AT 0xffe20
 .DBIT
 .CSEG
 .DB BITPOS(second),DATAPOS(second)-DATAPOS(first)
 SET1 second
";
    let list = sections(src);
    assert_eq!(list[1], ("FLAGS".into(), false, true, 2));
    assert_eq!(list[2], (".bit_ATFFE20".into(), false, true, 1));
    assert_eq!(ccrl(src).unwrap(), "00 03 71 00 03 00");
    assert_eq!(
        ccrl("s.y.m .EQU 0xFFE20\n SET1 \"s.y.m\".7\n").unwrap(),
        "71 72 20"
    );
    assert_eq!(
        ccrl("addr .EQU 0xFFE20\nbit .EQU 5\nsym .EQU addr.bit\n SET1 sym\n").unwrap(),
        "71 52 20"
    );
}

#[test]
fn exported_bits_have_separate_address_and_position_symbols() {
    use rsasm::symbol::Binding;
    let flags = assemble_dialect("rl78", CcRl, include_str!("../examples/renesas/flags.asm"));
    assert!(
        !flags.diags.has_errors(),
        "{}",
        flags.diags.render(&flags.sm, false)
    );
    let sym = |name| {
        flags
            .symbols
            .lookup(flags.interner.lookup(name).unwrap())
            .unwrap()
    };
    let pos = sym("__rsasm_bit_ready");
    assert_eq!(flags.symbols.get(pos).binding, Binding::Global);
    assert_eq!(flags.symbols.get(sym("ready")).binding, Binding::Global);
    assert_eq!(flags.symbol_number(pos), Some(3));
    let obj = assemble_dialect(
        "rl78",
        CcRl,
        include_str!("../examples/renesas/monitor.asm"),
    );
    assert!(
        !obj.diags.has_errors(),
        "{}",
        obj.diags.render(&obj.sm, false)
    );
    let at = |offset| {
        obj.relocs
            .iter()
            .filter(|r| r.offset == offset)
            .map(|r| (r.kind, r.addend))
            .collect::<Vec<_>>()
    };
    // GNU ld 2.47 with flags.ld yields 71 32 20 71 34 20 51 03 30 20 fe.
    assert_eq!(
        at(1),
        [
            (0x80, 0),
            (0x80, 4),
            (0x86, 0),
            (0x80, 2),
            (0x91, 0),
            (0x46, 0)
        ]
    );
    assert_eq!(at(2), [(0x80, 0), (0x80, 255), (0x90, 0), (0x46, 0)]);
    assert_eq!(at(4)[3], (0x80, 4));
    assert_eq!(ccrl(" SET1 later\n .EXTBIT later\n").unwrap(), "71 02 00");
    assert!(ccrl(" .EXTBIT unused\n").unwrap().is_empty());
}

#[test]
fn bit_symbols_and_sections_enforce_their_own_grammar() {
    fails("F .DBIT\n", "requires a bit section");
    fails(" .BSEG\n .DS 1\n", "not permitted in a bit section");
    fails(" .BSEG\n NOP\n", "not permitted in a bit section");
    fails(" .BSEG BSS\n", "not a relocation attribute");
    fails(" .BSEG BIT_AT 0x100000\n", "out of range");
    fails(" .BSEG\nfoo: .DBIT\n", "without a colon");
    fails(
        "flags .BSEG\nflags .DSEG BSS\n",
        "different relocation attribute",
    );
    fails("sym .EQU 0xFFE20.8\n", "bit position");
    fails("sym .EQU 0x100000.7\n", "bit address");
    fails("sym .SET 0xFFE20.1\n", "requires `.EQU`");
    fails("sym .EQU 0xFFE20.1\n .DB4 sym\n", "DATAPOS or BITPOS");
    fails(" SET1 sym\n", "not a bit symbol");
    fails(" .EXTBIT sym\nsym .EQU 0xFFE20.7\n", "already defined");
    fails(
        " .EXTBIT foo\n__rsasm_bit_foo .EQU 5\n SET1 foo\n",
        "already defined",
    );
    fails(" SET1 sym\n .BSEG BSS_BIT\nsym .DBIT\n", "explicit `!`");
}
