//! AC68080 encodings from the Apollo PRM and vasm 2.0f.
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

#[test]
fn apollo_fpu_result_registers_and_banks() {
    for (src, expected) in [
        (
            " fadd.x e0,e7,e8\n fsub.x e17,e10,fp4\n fmul.x fp5,e12,e6\n fdiv.d 8(a2),fp1,fp2",
            "7f 35 f2 00 03 a2 7d 2e f2 00 05 28 75 32 f2 00 16 23 77 00 f2 2a 54 a0 00 08",
        ),
        (
            " fdadd.x fp1,fp2,fp3\n fsdiv.x fp1,fp2,fp3\n fadd.x fp1,fp2,fp2\n fadd fp0,fp1,fp2",
            "73 00 f2 00 05 66 73 00 f2 00 05 60 71 00 f2 00 05 22 77 00 f2 00 00 a2",
        ),
        (
            " fmove.x e8,(a2)\n fmove.d (a0),e17\n fmove.l e1,d2\n fmove.d fp1,e9\n fmove.d e9,d3",
            "71 08 f2 12 68 00 71 03 f2 10 54 80 71 04 f2 02 60 80 71 02 f2 01 74 80 71 08 f2 03 74 80",
        ),
        (
            " fsqrt.x e17\n fneg.x e9\n ftst.x e8\n fcmp.x e8,fp1",
            "71 0f f2 00 04 84 71 0a f2 00 04 9a 71 08 f2 00 00 3a 71 08 f2 00 00 b8",
        ),
    ] {
        assert_eq!(hex(&text_dialect("68080", Motorola, src)), expected);
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "fadd.x %e0,%e7,%e8")),
        "7f 35 f2 00 03 a2"
    );
    for s in [
        " fadd.x fp1,fp2,e24",
        " fadd.x fp1,fp2,d3",
        " fadd.x fp1,e24,e1",
        " fmove.x fp1,fp2,fp3",
        " fneg.x e0,e1,e2",
        " fmove.d e1,e2",
    ] {
        errors_dialect("68080", Motorola, s);
    }
    errors_dialect("68060", Motorola, " fadd.x fp1,fp2,fp3");
    let a = assemble_dialect("68080", Motorola, " fadd.d value,e1,e2");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(), [6]);
}

#[test]
fn apollo_control_registers_and_cache_touch() {
    // AC68080 PRM, pp. 37 and 48. IEP3 replaced STH at the same selector.
    for (name, code) in [
        ("ccc", 0x809),
        ("iep1", 0x80a),
        ("iep2", 0x80b),
        ("bpc", 0x80c),
        ("bpw", 0x80d),
        ("dch", 0x80e),
        ("dcm", 0x80f),
        ("acc0", 0x81c),
        ("acc1", 0x81d),
        ("str", 10),
        ("stc", 11),
        ("sth", 12),
        ("iep3", 12),
        ("stb", 13),
        ("mwr", 14),
    ] {
        let src = format!(" movec {name},d1\n movec.l a3,{name}");
        let mut expected = vec![0x4e, 0x7a];
        expected.extend((0x1000_u16 | code).to_be_bytes());
        expected.extend([0x4e, 0x7b]);
        expected.extend((0xb000_u16 | code).to_be_bytes());
        assert_eq!(text_dialect("68080", Motorola, &src), expected, "{name}");
    }
    assert_eq!(
        hex(&text_dialect(
            "68080",
            Gas,
            "movec %ccc,%a1\ntouch 4(%a3,%d4.w)"
        )),
        "4e 7a 98 09 f6 33 40 04"
    );
    assert_eq!(
        hex(&text_dialect(
            "68080",
            Motorola,
            " touch -8(a2,d5.l)\n movec vbr,d0"
        )),
        "f6 32 58 f8 4e 7a 08 01"
    );
    for src in [
        " movec.w ccc,d1",
        " movec ccc,b0",
        " movec e1,ccc",
        " movec d0,acc2",
        " touch (a1)",
        " touch 2(pc,d2)",
        " touch 128(a0,d3)",
        " touch 0(a0,d3.w*2)",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " movec ccc,d1");
    errors_dialect("68060", Motorola, " touch 2(a0,d1)");
}

#[test]
fn apollo_b_registers_and_vector_bases() {
    // The A bit in the AMMX opcode selects B instead of A for memory.
    // With a data register it selects the upper 16 vector registers.
    for (src, expected) in [
        (
            " load.q (b0),d1\n load.q (b3)+,e23\n load.q -(b1),e1\n store.q e17,-(b1)",
            "ff 10 01 01 ff 5b 0f 01 ff 21 09 01 ff a1 90 04",
        ),
        (
            " load.q 8(b2),e16\n load.q 4(b3,d1.w*4),e17\n store.q e18,4(b3,d1.l*2)",
            "ff 6a 08 01 00 08 ff 73 09 01 14 04 ff b3 a0 04 1a 04",
        ),
        (
            " movea.l (a1),b2\n movea.l e1,b2\n lea (b2),a1\n lea.l (b7),sp",
            "14 51 71 04 14 41 43 ca 4f cf",
        ),
        (
            " load.q 123456(b1),d1\n load.q ([4,b4],8),e9",
            "ff 31 01 01 01 70 00 01 e2 40 ff 74 01 01 01 62 00 04 00 08",
        ),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect(
            "68080",
            Gas,
            "load.q %b3@+,%e23\nstore.q %e18,4(%b3,%d1.l*2)\nlea (%b2),%a1"
        )),
        "ff 5b 0f 01 ff b3 a0 04 1a 04 43 ca"
    );
    for src in [
        " load.q b2,e0",
        " load.q (a1,b2.w),d0",
        " load.q (b1,b2),d0",
        " lea (b0),b2",
        " lea (b3),d2",
        " movea.l b1,b0",
        " movea.l a0,b1",
        " movea.l (b3),b2",
    ] {
        errors_dialect("68080", Motorola, src);
    }
}

#[test]
fn ammx_register_ranges_pairs_and_graphics() {
    for (src, expected) in [
        (
            " bflyb 2(b3),e22,e16:e17\n bflyw.w #$f0f0,e0,e22:e23\n unpack1632 (b1),e8:e9",
            "ff eb e8 1c 00 02 ff 7c 8e 1d f0 f0 ff 51 00 1e",
        ),
        (
            " transhi d0-d3,d2:d3\n translo e8-e11,e18:e19\n minterm e16-e19,e16",
            "fe 00 02 02 ff 40 0a 03 ff 48 08 2a",
        ),
        (
            " pmul88 d1,d2,d3\n pcmpgeb d1,d2,d3\n pcmpgew.w #2,e15,e22\n pnot e15,e22",
            "fe 01 23 18 fe 01 23 2c ff fc 7e 2d 00 02 ff fc 7e 0a ff ff",
        ),
        (
            " storem3 d0,#3,(a0)\n storem3 d0,d3,(a0)\n storem3 e18,#1,(b4)+",
            "fe 10 03 26 fe 10 03 26 ff 9c a1 26",
        ),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "translo %e8-%e11,%e18:%e19")),
        "ff 40 0a 03"
    );
    for src in [
        " bflyb (a0),e0,e1:e2",
        " bflyw d0,d1,d2:d4",
        " bflyw d0,d1,d2",
        " unpack1632 e0,e23:e24",
        " translo d0-d2,d4:d5",
        " transhi e1-e4,d0:d1",
        " translo d0-d3,d1:d2",
        " transhi e4-e7,e8:e11",
        " minterm (a0),e0",
        " minterm d0-d7,d1",
        " minterm #1,d0",
        " storem3 d0,#4,(a0)",
        " pnot (a0),d1",
        " pcmpgeb.w d1,d2,d3",
    ] {
        errors_dialect("68080", Motorola, src);
    }
}

#[test]
fn apollo_linear_and_wrapped_textures() {
    // PRM pp. 75, 82 and 83. The low byte of the extension distinguishes
    // linear coordinate registers from the wrapped size and format bits.
    for (src, expected) in [
        (
            " tex (a0,a1,a2*d3),d4\n rex d4,(a0,a1,a2*d3)",
            "fe 30 34 3e a0 09 fe 30 34 3f a0 09",
        ),
        (" tex (a7,a4,a6*e14),e20", "fe f7 6c 3e e0 0c"),
        (
            " tex8.512 (a0,(a1,a2)),d3\n tex16.256 (a0,(a1,a2)),d3\n tex24.64 (a0,(a1,a2))*d0,d3",
            "fe 30 23 3e 98 60 fe 30 23 3e 9a 51 fe 30 23 3e 9e 82",
        ),
        (
            " tex.b a0,a1,a2,#0,d3\n tex.w a0,a1,a2,#128,d3\n tex.w a0,a1,a2,#256,d3",
            "fe 30 23 3e 98 00 fe 30 23 3e 9a 31 fe 30 23 3e 9a 51",
        ),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "tex (%a0,%a1,%a2*%d3),%d4")),
        "fe 30 34 3e a0 09"
    );
    for src in [
        " tex (b1,a1,a2*d3),d1",
        " tex (a0,a1,a2),d3",
        " rex d1,(a0,a1,a2*a3)",
        " tex.w a0,a1,a2,#32,d3",
        " tex8.32 (a0,(a1,a2)),d3",
        " tex16.128 (a0,(a1,a2)),e2",
        " tex24.64 (a0,(a1,a2))*d1,d3",
        " tex16.64 (a0,(a1,a2))*d0,d3",
        " tex.w (a0,a1,a2*d3),d4",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " tex (a0,a1,a2*d3),d4");
}

#[test]
fn scalar_e_registers_use_the_destination_bank_for_unary_operations() {
    // PRM p. 14 specifies AA=BB for single-register operations. vasm
    // 2.0f only sets AA, which the manual says these instructions ignore.
    for (src, expected) in [
        (
            " neg.l e0\n not.l e8\n tst.w e17\n negx.w e10",
            "71 05 44 80 71 0a 46 80 71 0f 4a 41 71 0a 40 42",
        ),
        (
            " st e0\n sne.b e2\n swap e22\n ext.l e5\n extb.l e5\n extuw e17",
            "71 05 50 c0 71 05 56 c2 71 0f 48 46 71 05 48 c5 71 05 49 c5 71 0f 4d c1",
        ),
        (
            " bfset e5{2:8}\n bfchg e17{d1:d4}\n bfclr e8{0:10}\n bftst e0{0:32}",
            "71 05 ee c5 00 88 71 0f ea c1 08 64 71 0a ec c0 00 0a 71 05 e8 c0 00 00",
        ),
        (
            "loop: dbra e0,loop\n dbne.w e17,loop",
            "71 05 51 c8 ff fc 71 0f 56 c9 ff f6",
        ),
        (
            " addi.l #1,e0\n cmpi.w #0,e1\n ori.w #3,e4\n btst #2,e1\n bset e1,e4\n roxl.l #2,e0",
            "71 01 06 80 00 00 00 01 71 01 0c 41 00 00 71 01 00 44 00 03 71 01 08 01 00 02 71 05 03 c4 71 01 e5 90",
        ),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "addil #1,%E0\nbfset %e5{2:8}")),
        "71 01 06 80 00 00 00 01 71 05 ee c5 00 88"
    );
    for src in [
        " bfset e24{2:8}",
        " dbra e24,loop",
        " ext.l e24",
        " fneg.x e0{0:8}",
        " bset #256,e3",
    ] {
        errors_dialect("68080", Motorola, src);
    }
}

#[test]
fn extended_short_displacements_and_reserved_values() {
    // PRM pp. 15-17. The odd encodings fold in the next 128 bytes on
    // either side. $ff remains the escape to the 32-bit form.
    for (src, expected) in [
        (" bra.s2 *+130", "60 01"),
        (" bsr.b2 *+256", "61 7f"),
        (" beq.s+ *-254", "67 81"),
        (" bne.s+ *-130", "66 fd"),
        (" bcc.s *-126", "64 80"),
        (" bra.s *+128", "60 7e"),
        (" bra *-128", "60 00 ff 7e"),
        (" bra *+130", "60 01"),
        (" bra *+258", "60 00 01 00"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    for src in [
        " bra.s2 *+2",
        " bra.s2 *+3",
        " bra.b2 *-128",
        " bne.s+ *+258",
        " bsr.s *-256",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " bra.s2 *+130");
    errors_dialect("68060", Motorola, " bra.s *+130");
}

#[test]
fn long_loop_counters_preserve_the_low_bit_through_relaxation() {
    for (src, expected) in [
        (" dbra.l d0,*", "51 c8 ff ff"),
        (" dbeq.l e8,*", "71 0a 57 c8 ff fd"),
        (" fdbeq.l d2,*", "f2 4a 00 01 ff fd"),
        (" fdbra.w d5,*", "f2 4d 00 00 ff fc"),
        (" dbne.l d7,next\nnext: rts", "56 cf 00 03 4e 75"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    let bytes = text_dialect("68080", Gas, "dbra.l %e16,far\n.space 40000\nfar: rts");
    assert_eq!(
        hex(&bytes[..14]),
        "71 0f 51 c8 00 05 60 06 60 ff 00 00 9c 44"
    );
    let obj = assemble_dialect("68080", Gas, "fdbeq.l %d3,external");
    assert!(
        !obj.diags.has_errors(),
        "{}",
        obj.diags.render(&obj.sm, false)
    );
    assert_eq!(obj.relocs.len(), 1);
    assert_eq!((obj.relocs[0].offset, obj.relocs[0].addend), (4, 1));
    for src in [
        " dbra.l d0,*+1",
        " dbra.w d0,*+1",
        " dbne.l e24,*",
        " fdbeq.l d2,*-1",
        " fdbf.b d2,*",
        " fdbra.l a1,*",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " dbra.l d0,*");
    errors_dialect("68060", Motorola, " fdbeq.l d2,*");
}

#[test]
fn apollo_mac_selects_accumulators_scale_and_data_banks() {
    // AC68080 PRM pp. 25–26, core 12898. The accumulator selectors
    // occupy bits 4 and 0. Both are set when MSAC updates ACC1.
    for (src, expected) in [
        (" maac d1,d2,acc0", "4c 01 20 20"),
        (" msac e10,e17<<,acc1", "4c 02 1e f5"),
        (" masac d1,d2,acc0,acc1", "4c 01 24 30"),
        (" maaac.l (a1)+,d4,acc1,acc0", "4c 19 40 21"),
        (" mssac -16(a5),e9>>,acc1,acc0", "4c 2d 1c ad ff f0"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "msac %e10,%e17<<,%acc1")),
        "4c 02 1e f5"
    );
    for src in [
        " maac.w d1,d2,acc0",
        " msac e24,d2,acc1",
        " masac d0,d1,acc0,acc0",
        " masac d0,d1,acc0",
        " maaac (b0),d1,acc1,acc0",
        " maac d1,a2,acc0",
        " maac d1,d2<<2,acc0",
        " maac d1,d2,acc2",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " maac d1,d2,acc0");
}

#[test]
fn apollo_moves_use_the_register_extensions_on_core_12898() {
    // PRM pp. 30, 39, 42–44. These include the newer $0E MOVS and
    // MOVZ and MOVE2 encodings, which differ from the older vasm forms.
    for (src, expected) in [
        (" moveh d3,(a1)+", "0e 59 38 13"),
        (" moveh.w -(a7),e19", "0e 67 30 d3"),
        (" movs.b d1,d2", "0e 01 20 14"),
        (" movs.w (a1),d2", "0e 51 20 14"),
        (" moves.w (a1),d2", "0e 51 20 00"),
        (" movs.b #42,e7", "0e 3c 70 54 00 2a"),
        (" movz.w e9,e17", "0e 41 12 d6"),
        (" move2.w (a0),d2:d3", "0e 50 24 03"),
        (" move2.l e17:e9,8(a2)", "0e aa 1c e1 00 08"),
        (" movz2.w (a0),d2:d3", "0e 50 20 d2"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "move2.l %e17:%e9,8(%a2)")),
        "0e aa 1c e1 00 08"
    );
    for src in [
        " moveh.b d0,(a2)",
        " movz.l d1,d2",
        " movs.b (a2),(a1)",
        " movs.b e24,d1",
        " movz.w d3,#5",
        " move2.l #42,d0:d1",
        " move2.w d0,d2:d3",
        " move2.b d2:d3,d4:d5",
        " move2.l (a0),e1:e24",
        " movz2.w d0:d1,(a0)",
        " movz2.l (a1),d2:d3",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    let obj = assemble_dialect(
        "68080",
        Motorola,
        " maac address,d2,acc0\n move2.l d0:d1,dest",
    );
    assert!(
        !obj.diags.has_errors(),
        "{}",
        obj.diags.render(&obj.sm, false)
    );
    assert_eq!(
        obj.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [4, 12]
    );
}

#[test]
fn explicit_apollo_fp_conversion_direction_and_rounding() {
    for (src, expected) in [
        (" floadi.w e2,e3", "71 05 f2 02 51 80"),
        (" fstorei.w e2,e3", "71 05 f2 03 71 00"),
        (" floadi.d e2,e19", "71 07 f2 02 55 80"),
        (" fstorei.d e2,e19", "71 07 f2 03 75 00"),
        (" fmoveurz.l e9,e22", "71 0b f2 06 60 83"),
        (" fmoverz.b e11,e20", "71 0b f2 04 79 81"),
        (" fmove.x fp1,e2", "71 01 f2 00 05 00"),
        // PRM pp. 89 and 90 also permit extended format to Dn and
        // signed or unsigned round-to-zero transfers to memory.
        (" fmove.x fp3,d1", "f2 01 69 80"),
        (" fmove.x e10,d1", "71 08 f2 01 69 00"),
        (" fmoverz.w fp4,(a3)+", "f2 1b 72 01"),
        (" fmoveurz.l e17,8(a2)", "71 0c f2 2a 60 83 00 08"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    for src in [
        " floadi.w e2,e24",
        " fstorei.d fp1,e2",
        " fstorei.w e2,d0",
        " floadi.w (a0),fp1",
        " fmoveurz.s fp1,d1",
        " fmoverz.l d0,d1",
        " fmoverz.b fp0,#0",
        " fmoverz.w e2,e24",
        " fmoverz.l e2,(b1)",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " fmoverz.l fp1,d2");
}

#[test]
fn apollo_block_operations_and_masks() {
    // Apollo PRM pp. 18 and 32–36. The two effective addresses occupy
    // different opcode words. Their extensions follow in source order.
    for (src, expected) in [
        (
            " clr8 (a0)\n clr16 -(a2)\n clr32 4(a1)",
            "0e 10 08 1e 0e 62 08 1e 0e a9 08 1e 00 04",
        ),
        (" move8 (a1)+,(a2)+", "0e d9 44 1a"),
        (" move16 (a1),(a2)", "0e d1 54 12"),
        (" move32 4(a0),8(a1)", "0e e8 64 29 00 04 00 08"),
        (
            " move8bm (a0),(a1)\n move8wm (a0),(a1)",
            "0e d0 a4 11 0e d0 b4 11",
        ),
        (
            " move16bm (a0),(a1)\n move16wm (a0),-(a5)",
            "0e d0 c4 11 0e d0 d4 25",
        ),
        (
            " move32bm (a0),(a1)\n move32wm (a0),(a1)",
            "0e d0 e4 11 0e d0 f4 11",
        ),
        (" move16c d3,(a1),(a2)", "04 d1 64 12"),
        (" move16c e10,(a1),$1000", "04 d1 54 38 10 00"),
        (" mov16cbm e23,8(a0),12(a1)", "0a e8 fc 29 00 08 00 0c"),
        (" move16cwm d0,(a0),(a2)", "0c d0 04 12"),
        // Preserve the original 68040 encodings.
        (" move16 (a1)+,(a2)+", "f6 21 a0 00"),
        (" move16 (a3),$1000", "f6 13 00 00 10 00"),
        (" move16 $20000,(a5)+", "f6 0d 00 02 00 00"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "move16cbm %e23,8(%a0),12(%a1)")),
        "0a e8 fc 29 00 08 00 0c"
    );
    let a = assemble_dialect("68080", Motorola, " move32 first,second\n clr8 third");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [4, 8, 16]
    );
    for src in [
        " clr8 d0",
        " clr16 (pc)",
        " clr16.l (a1)",
        " clr32 e1",
        " move8 e0,(a1)",
        " move16 (a0),b2",
        " move32 (b2),(a0)",
        " move16wm (a1),#7",
        " move8bm (a2),4(pc)",
        " move16c e24,(a0),(a1)",
        " move16cbm d1,(a0)+,(a1)",
        " move16cwm d2,(a0),-(a1)",
        " mov16c (a0),(a1)",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " move8 (a1),(a2)");
}

#[test]
fn apollo_long_products_quotients_and_remainders() {
    // Apollo PRM pp. 22 and 45. A, Q/L and Dr/Dh each reach all 32 registers.
    for (src, expected) in [
        (" mulu.l e1,e2", "4c 01 21 40"),
        (" muls.l e9,e18:e3", "4c 01 3e 5a"),
        (" muls.l a1,d3:d2", "4c 09 2c 03"),
        (" divs.l e1,d2", "4c 41 29 02"),
        (" divs.l d1,e2", "4c 41 28 4a"),
        (" divs.l e1,d2:e3", "4c 41 3d 42"),
        (" divu.l d1,d2:e3", "4c 41 34 42"),
        (" divul.l d1,e10:e3", "4c 41 30 52"),
        (" divsl.l e10,e9:e19", "4c 42 3a d1"),
        (" divu.l d1,d2", "4c 41 20 02"),
        (" mulu.l 8(a3),e23:e8", "4c 2b 04 9f 00 08"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "mulsl %e9,%e18,%e3")),
        "4c 01 3e 5a"
    );
    let a = assemble_dialect("68080", Motorola, " muls.l #coef,e1:e2");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(), [4]);
    for src in [
        " mulu.l e24,d2",
        " muls.w e0,d0",
        " divs.w d0,e4",
        " divs.l (b3),d0",
        " divu.l (a1),e24:d2",
        " divu.l (a1),d1:e24",
        " divsl.l d1,(a0)",
        " moviw.l #7,a0",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " muls.l d1,e0");
}

#[test]
fn apollo_nea_move_and_movex_use_the_core_12898_register_fields() {
    // Pages 27 and 40. Source bank in 9:8 and destination bank in 7:6
    // for a read. MOVEX from a register to memory reverses direction.
    for (src, expected) in [
        (" move.b e0,e8", "0e c0 05 80"),
        (" move.w e9,e23", "0e c1 16 c7"),
        (" move.l e10,e3", "0e c2 36 43"),
        (" move.l (a0)+,e17", "0e d8 34 c1"),
        (" move.l e1,8(a2)", "0e c1 35 2a 00 08"),
        (" movex.l d1,e3", "0e 81 30 50"),
        (" movex.l e10,e3", "0e 82 32 50"),
        (" movex.w (a1),e3", "0e 51 30 50"),
        (" movex.l e16,(a3)", "0e 93 08 d0"),
        // The option leaves classic and B register transfers alone.
        (" move.l d0,d1", "22 00"),
        (" move.l e1,a2", "71 04 24 41"),
        (" move.l e1,b2", "71 04 14 41"),
    ] {
        assert_eq!(
            hex(&text_dialect("68080,nea", Motorola, src)),
            expected,
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect(
            "68080",
            Gas,
            ".arch 68080,nea\nmovel %e10,%e3\n.arch 68080,no-nea\nmovel %e10,%e3"
        )),
        "0e c2 36 43 71 09 26 02"
    );
    let a = assemble_dialect("68080,nea", Motorola, " move.l #val,e7\n movex.l e16,ext");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [4, 12]
    );
    for src in [
        " move.b a1,e2",
        " move.l e24,e0",
        " movex.b e1,e2",
        " movex.w e0,#3",
    ] {
        errors_dialect("68080,nea", Motorola, src);
    }
    assert!(rsasm::arch::lookup("68060,nea").is_none());
}

#[test]
fn apollo_three_operand_integer_shorthand_matches_fusion_pairs() {
    // The first example is the instruction pair on page 4. Page 103
    // lists common pairs that the CPU can execute as one operation.
    for (src, pair) in [
        ("add.l #120,d1,d2", "move.l #120,d2\n add.l d1,d2"),
        ("sub.w d0,d1,d2", "move.l d1,d2\n sub.w d0,d2"),
        ("addq.l #1,e7,e8", "move.l e7,e8\n addq.l #1,e8"),
        ("subi.l #8,d3,d4", "move.l d3,d4\n subi.l #8,d4"),
        ("add.l #5,e1,e2", "move.l e1,e2\n addi.l #5,e2"),
        ("andi.w #7,d0,d2", "move.l d0,d2\n andi.w #7,d2"),
        ("or.w #8,e3,e1", "move.l e3,e1\n ori.w #8,e1"),
        ("eor.b d7,d1,d0", "move.l d1,d0\n eor.b d7,d0"),
        ("bset d2,d3,d4", "move.l d3,d4\n bset d2,d4"),
        ("bclr #31,d2,d1", "move.l d2,d1\n bclr #31,d1"),
        ("asr.l d1,d2,d3", "move.l d2,d3\n asr.l d1,d3"),
        ("lsl.l #4,e0,e8", "move.l e0,e8\n lsl.l #4,e8"),
        ("ror.b #8,d7,d6", "move.l d7,d6\n ror.b #8,d6"),
        ("sub.w d1,d2,d2", "sub.w d1,d2"),
        ("add.l d1,d2,d1", "add.l d2,d1"),
    ] {
        assert_eq!(
            text_dialect("68080", Motorola, &format!(" {src}")),
            text_dialect("68080", Motorola, &format!(" {pair}")),
            "{src}"
        );
    }
    assert_eq!(
        hex(&text_dialect("68080", Gas, "addl #120,%d1,%d2")),
        "24 3c 00 00 00 78 d4 81"
    );
    let a = assemble_dialect("68080", Motorola, " add.l #x,d1,d2\n subi.l #y,d1,d2");
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [2, 12]
    );
    for src in [
        " sub.l d0,d1,d0",
        " add.w d0,d1,d0",
        " eor.b e0,e1,e0",
        " lsr.l d0,d1,d0",
        " add.l (a1),d1,d2",
        " and.l d0,(a1),d2",
        " eor.l d0,d1,(a0)",
        " or.l d0,d1,e24",
        " addq.l #9,d1,d2",
        " ror.w #0,d0,d1",
        " cmp.l d0,d1,d2",
    ] {
        errors_dialect("68080", Motorola, src);
    }
    errors_dialect("68060", Motorola, " add.l d0,d1,d2");
}

#[test]
fn apollo_id_six_floating_point_encodings_are_opt_in() {
    // The experimental ID-6 format, PRM pp. 92–100, has no BANK prefix.
    let cpu = "68080,apollo-fpu";
    for (src, expected) in [
        (" fadd fp1,fp2,fp3", "fc 01 23 88"),
        (" fsub e18,e14,e23", "fc da 6f 89"),
        (" fmul.d (b2)+,fp1,e11", "fd 5a 13 4b"),
        (" fdiv.s e8,e1,e2", "fd 00 9a 2c"),
        (" fsqrt.s #1.5,fp2", "fc 3c 02 2f 3f c0 00 00"),
        (" fneg.l d1,fp0", "fc 01 10 0f"),
        (" fabs.d (a2),e13", "fc 52 25 4f"),
        (" fcmp e20,e19", "fc 5c 3b 8f"),
        (" fadd.l 8(b1,d2.l*2),e8,fp3", "fd b1 03 08 2a 08"),
        // Two-operand FADD stays a normal 6888x operation.
        (" fadd.x fp1,fp2", "f2 00 05 22"),
    ] {
        assert_eq!(hex(&text_dialect(cpu, Motorola, src)), expected, "{src}");
    }
    assert_eq!(
        hex(&text_dialect(
            "68080",
            Gas,
            ".arch 68080,apollo-fpu\nfadd %fp1,%fp2,%fp3\n.arch 68080,no-apollo-fpu\nfadd %fp1,%fp2,%fp3"
        )),
        "fc 01 23 88 73 00 f2 00 05 22"
    );
    let a = assemble_dialect(
        cpu,
        Motorola,
        " fmul.l #coef,e7,e3\n fdiv.d external_data,e23,fp0",
    );
    assert!(!a.diags.has_errors(), "{}", a.diags.render(&a.sm, false));
    assert_eq!(
        a.relocs.iter().map(|r| r.offset).collect::<Vec<_>>(),
        [4, 12]
    );
    for src in [
        " fadd.w (a1),fp1,fp2",
        " fmul.l a1,e0,e1",
        " fsub.s e24,e0,e1",
        " fdiv.d (b0),e24,fp1",
        " fabs (a1),fp1",
        " fcmp.d (a1),d1",
        " fsqrt.s fp0,e2",
        " fneg.d b0,e1",
    ] {
        errors_dialect(cpu, Motorola, src);
    }
    assert!(rsasm::arch::lookup("68060,apollo-fpu").is_none());
}

#[test]
fn apollo_legacy_scalar_and_b_address_forms_match_vasm() {
    for (src, expected) in [
        (" andn.l d1,d2", "0e 81 20 07"),
        (" andn.w d1,(a2)", "0e 52 18 07"),
        (" andn.l #123,d1", "0e bc 10 07 00 00 00 7b"),
        (" transilo e12-e15,e20:e21", "ff 44 1c 03"),
    ] {
        assert_eq!(hex(&text_dialect("68080", Motorola, src)), expected);
        errors_dialect("68060", Motorola, src);
    }
    let cpu = "68080,legacy-b";
    for (src, expected) in [
        (" add.l b1,8(a1)", "0e a9 98 88 00 08"),
        (" add.b a0,(b2)", "0e 12 89 08"),
        (" sub.l 4(b3,d1.w*2),a2", "0e b3 a1 09 12 04"),
        (" cmp.w b1,d0", "0e 49 01 0a"),
        (" moves.l a2,(b1)+", "0e 99 a9 00"),
        (" moves.w #7,d3", "0e 7c 30 00 00 07"),
        (" andn.l b1,b5", "0e 89 d1 87"),
        (" max.w b3,(b2)+", "0e 5a b9 83"),
        (" cmpa.l b7,b3", "77 df"),
        (" adda.l b3,a5", "7b eb"),
        (" suba.l (a2),b3", "77 12"),
        (" adda.l #123,b2", "75 7c 00 00 00 7b"),
    ] {
        assert_eq!(hex(&text_dialect(cpu, Motorola, src)), expected, "{src}");
        errors_dialect("68080", Motorola, src);
    }
    assert_eq!(
        hex(&text_dialect(
            cpu,
            Gas,
            "addl %b1@,%d0\naddal %b3,%a5\nsub.l 4(%b3,%d1.w*2),%a2"
        )),
        "0e 91 01 08 7b eb 0e b3 a1 09 12 04"
    );
    for src in [
        " add.l -(b1),d0",
        " andn.l e1,d2",
        " adda.w d1,b2",
        " adda.l (b1),b3",
        " move.l (b1),d0",
        " cmp.l (b1),(b2)",
        " sub.b (b0),e2",
    ] {
        errors_dialect(cpu, Motorola, src);
    }
    // A parenthesized B register must never produce a symbol relocation.
    errors_dialect("68080", Motorola, " move.l (b1),d0");
    errors_dialect("68080", Motorola, " fadd.d (b1),fp2,fp3");
    assert!(rsasm::arch::lookup("68060,legacy-b").is_none());
}
