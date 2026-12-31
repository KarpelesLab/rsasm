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
            .blkb\n.blkw\n.blkb 2\n.byte 5"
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
