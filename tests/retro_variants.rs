//! ISA boundaries and addressing modes added by derivatives of the original
//! 6502 and Z80. Run in the conventional eight-bit source dialect.
#![cfg(feature = "retro")]

mod common;
use common::{assemble_flat_dialect, hex, text_dialect};
use rsasm::lexer::Dialect::EightBit;

#[track_caller]
fn enc(cpu: &str, src: &str, expected: &str) {
    assert_eq!(
        hex(&text_dialect(cpu, EightBit, src)),
        expected,
        "{cpu}: {src}"
    );
}

#[track_caller]
fn reject(cpu: &str, src: &str) {
    let asm = assemble_flat_dialect(cpu, EightBit, &format!("    {src}"), 0);
    assert!(asm.diags.has_errors(), "{cpu} accepted {src}");
}

#[test]
fn wdc_cmos_additions() {
    enc(
        "65c02",
        "ora ($21)\nand ($21)\neor ($21)\nadc ($21)\nsta ($21)\nlda ($21)\ncmp ($21)\nsbc ($21)",
        "12 21 32 21 52 21 72 21 92 21 b2 21 d2 21 f2 21",
    );
    enc(
        "65c02",
        "tsb $21\ntrb $3456\ninc a\ndec\nbit #$ff\nbit $21,x\nbit $3456,x\njmp ($21,x)",
        "04 21 1c 56 34 1a 3a 89 ff 34 21 3c 56 34 7c 21 00",
    );
    enc(
        "w65c02",
        "stz $21\nstz $21,x\nstz $3456\nstz $3456,x\nphx\nphy\nply\nplx\nwai\nstp",
        "64 21 74 21 9c 56 34 9e 56 34 da 5a 7a fa cb db",
    );
    reject("65c02", "lda ($1234)");
    reject("6502", "stz $34");
}

#[test]
fn direct_page_bits_and_relative_targets() {
    enc(
        "65c02",
        "top: smb7 $12\nrmb 1,$12\nbbs 6,$12,top\nbbr0 $12,exit\nnop\nexit:",
        "f7 12 17 12 ef 12 f9 0f 12 01 ea",
    );
    for s in [
        "rmb 8,0",
        "smb -1,1",
        "smb7 $100",
        "bbr3 $40",
        "bbs0 $50,140",
    ] {
        reject("65c02", s);
    }
}

#[test]
fn dtv_reuses_the_cmos_indirect_opcodes() {
    enc(
        "dtv",
        "here: sac #1\nsir #$f2\nbra here",
        "32 01 42 f2 12 fa",
    );
    enc("65c02", "here: bra here", "80 fe");
    reject("dtv02", "stz $20");
    reject("65c02", "sac #$40");
}

#[test]
fn hudson_direct_page_and_block_transfers() {
    enc(
        "hu6280",
        "lda $20fe\nsta ($2001),y\nsta $2100\ntst #1,$2010\ntst #2,$10,x\ntst #3,$3456\ntst #4,$3456,x",
        "a5 fe 91 01 8d 00 21 83 01 10 a3 02 10 93 03 56 34 b3 04 56 34",
    );
    enc(
        "huc6280",
        "tii $1234,$4567,$89ab\ntdd 1,2,3\ntin 4,5,6\ntia 7,8,9\ntai 10,11,12",
        "73 34 12 67 45 ab 89 c3 01 00 02 00 03 00 d3 04 00 05 00 06 00 e3 07 00 08 00 09 00 f3 0a 00 0b 00 0c 00",
    );
    enc(
        "huc6280",
        "sax\nsay\nsxy\ncla\nclx\ncly\nst0 #1\nst1 #2\nst2 #3\ntma #4\ntam #5\ncsl\ncsh\nset\nhere: bsr here",
        "22 42 02 62 82 c2 03 01 13 02 23 03 43 04 53 05 54 d4 f4 44 fe",
    );
    reject("huc6280", "tst #0,$33,y");
    reject("huc6280", "tii $1,$2");
    reject("huc6280", "wai");
}
