//! AC68080 register banking and AMMX encodings, verified with vasm 2.0f.
#![cfg(feature = "m68k")]

mod common;
use common::*;
use rsasm::lexer::Dialect::{Gas, Motorola};

#[test]
fn apollo_68080_instructions() {
    for (src, expected) in [
        (
            " load.q (a0)+,e0\n loadi.q #$123456789abcdef0,e7\n store.q e23,-(a1)\n storem e16,e8,(a0)",
            "fe 18 08 01 fe 3c 1f 01 12 34 56 78 9a bc de f0 fe a1 f0 04 fe d0 80 05",
        ),
        (
            " paddb e8,e9,e10\n paddw d1,e8,d2\n psubusb.w #1,d1,d2\n pmulh -16(a0),d1,e10\n pmaxuw d1,d2,d3\n peor d1,d2,d3",
            "ff c0 12 10 fe 81 02 11 ff 3c 12 16 00 01 fe 68 12 1a ff f0 fe 01 23 37 fe 01 23 0a",
        ),
        (
            " packuswb e8,d0,e7\n vperm #$12345678,e8,e9,e10\n lsrq d1,d2,d3\n minterm d1,d2\n pcmpeqb d1,d2,d3",
            "fe 8f 00 06 ff ff 12 00 12 34 56 78 fe 01 23 39 fe 01 02 2a fe 01 23 20",
        ),
        (
            " movex.l e1,d2\n movex.l d1,(a2)\n mov3q #-1,a3\n perm #$123,d1,d2\n max.l #1,d1\n abs.b d1,d2\n extuw d7\n extub d1",
            "71 04 0e 82 18 10 0e 92 18 10 a0 4b 4c c1 21 23 0e bc 10 03 00 00 00 01 0e 01 20 01 4d c7 4b c1",
        ),
        (
            " addiw.l #1,8(a0)\n moviw.l #1,8(a0)\n cmpiw.l #5,d0\n move.l d1,e3\n move.l e23,4(a7)\n add.l e0,e8\n move.l (a0),b3\n lea 4(a0),b2\n add.l #1,b3\n add.l b1,d2",
            "06 e8 00 01 00 08 31 7d 00 01 00 08 4e 00 00 05 71 01 26 01 71 0c 2f 47 00 04 71 06 d0 80 16 50 45 68 00 04 0e bc b0 88 00 00 00 01 75 f1",
        ),
    ] {
        assert_eq!(hex(&text_dialect("68080", Motorola, src)), expected);
    }
    assert_eq!(
        hex(&text_dialect("ac68080", Gas, "paddb %e8,%e9,%e10")),
        "ff c0 12 10"
    );
}

#[test]
fn reject_invalid_apollo_forms() {
    for src in [
        " paddb e24,e0,e1",
        " paddb d0,d1,(a0)",
        " load.q (a1),e24",
        " paddb.w d0,d1,d2",
        " mov3q #0,d1",
        " perm #4096,d1,d2",
        " store.q e0,#1",
        " movex.b d1,d2",
        " move.l e24,d1",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    for src in [
        " paddb d1,d2,d3",
        " perm #1,d1,d2",
        " movex.l d1,d2",
        " mov3q #1,d1",
    ] {
        errors_dialect("68060", Motorola, src);
    }
}

#[test]
fn prefix_and_coprocessor_words_advance_fixup_offsets() {
    let a = assemble_dialect("68080", Motorola, " move.l #foo,e2\n load.q bar,e3");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [4, 12]
    );
}
