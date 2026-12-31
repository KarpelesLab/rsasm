//! Scalar FP encoding and register constraints checked against GNU as 2.47
//! and LLVM 22, with assembler-specific aliases tested separately.
#![cfg(feature = "riscv")]

mod common;
use common::*;

#[test]
fn fp_half() {
    let src = "flh fa0,-8(a1)
         fsh fa1,4(a2)
         fadd.h fa0,fa1,fa2
         fmadd.h fa3,fa4,fa5,fa6,rtz
         fneg.h fa7,fa0
         fgt.h a0,fa0,fa1
         fcvt.d.h fa1,fa2
         fcvt.h.d fa2,fa1,rup
         fcvt.lu.h a1,fa1,rmm";
    assert_eq!(
        hex(&text_for("rv64id_zfh", src)),
        "07 95 85 ff 27 12 b6 00 53 f5 c5 04 c3 16 f7 84 d3 18 a5 24 53 95 a5 a4 d3 05 26 42 53 b6 15 44 d3 c5 35 c4"
    );
}

#[test]
fn fp_minimal() {
    let src = "fmv.h.x ft3,a0
         fmv.x.h a1,ft4
         fcvt.s.h fa0,fa1
         fcvt.h.s fa0,fa1,rdn
         fcvt.bf16.s fa1,fa2,rne
         fcvt.s.bf16 fa2,fa3";
    assert_eq!(
        hex(&text_for("rv32i_zfbfmin_zfhmin", src)),
        "d3 01 05 f4 d3 05 02 e4 53 85 25 40 53 a5 05 44 d3 05 86 44 53 86 66 40"
    );
}

#[test]
fn fp_quad() {
    let src = "flq f31,(a0)
         fsq ft0,2032(sp)
         fsgnjn.q ft3,ft2,ft1
         fnmadd.q fa0,fa1,fa2,fa3,rup
         fabs.q f31,f1
         fge.q t0,ft1,ft2
         fcvt.q.lu ft1,a2
         fcvt.d.q ft3,ft4,rmm
         fcvt.q.d ft1,ft2";
    assert_eq!(
        hex(&text_for("rv64iq", src)),
        "87 4f 05 00 27 48 01 7e d3 11 11 26 4f b5 c5 6e d3 af 10 26 d3 02 11 a6 d3 00 36 d6 d3 41 32 42 d3 00 11 46"
    );
}

#[test]
fn fp_zfa() {
    let src = "fround.h fa1,fa2
         froundnx.s fa2,fa3,rtz
         fminm.d fa1,fa3,fa2
         fltq.h a0,fa2,fa3
         fleq.s a1,fa1,fa2
         fcvtmod.w.d a2,fa1,rtz
         fmvp.d.x fa0,a1,a2
         fmvh.x.d a3,fa1";
    assert_eq!(
        hex(&text_for("rv32id_zfh_zfa", src)),
        "d3 75 46 44 53 96 56 40 d3 a5 c6 2a 53 55 d6 a4 d3 c5 c5 a0 53 96 85 c2 53 85 c5 b2 d3 86 15 e2"
    );
}

#[test]
fn fp_q_pairs() {
    let src = "fmvp.q.x ft0,t0,t1
         fmvh.x.q t2,ft0
         fround.q ft2,ft1,rne";
    assert_eq!(
        hex(&text_for("rv64iq_zfa", src)),
        "53 80 62 b6 d3 03 10 e6 53 81 40 46"
    );
}

#[test]
fn fp_literals() {
    let src = "fli.s fa0,-1.0
         fli.h ft1,min
         fli.s ft2,0x1p-16
         fli.s ft3,0x1.4p-2
         fli.s ft4,0.875
         fli.h ft5,0x1.cp+0
         fli.s ft6,1.28e2
         fli.h ft7,inf
         fli.h fa1,nan";
    assert_eq!(
        hex(&text_for("rv64if_zfa_zfh", src)),
        "53 05 10 f0 d3 80 10 f4 53 01 11 f0 d3 81 14 f0 53 82 17 f0 d3 82 19 f4 53 03 1d f0 d3 03 1f f4 d3 85 1f f4"
    );
}

#[test]
fn fp_inx() {
    let src = "fadd.s a0,a1,a2
         fmadd.h x31,t1,t2,t3,rne
         fcvt.h.s a1,a2,rdn
         fcvt.s.h a2,a1
         fabs.h a3,a4
         fclass.h t0,a1
         frsr a0
         fssr a0,a1";
    assert_eq!(
        hex(&text_for("rv64i_zhinx", src)),
        "53 f5 c5 00 c3 0f 73 e4 d3 25 06 44 53 86 25 40 d3 26 e7 24 d3 92 05 e4 73 25 30 00 73 95 35 00"
    );
}

#[test]
fn fp_dinx() {
    let src = "fadd.d a0,a2,a4
         fmadd.d x30,x2,x4,x6
         fcvt.s.d a1,a2
         fcvt.d.s a2,a1
         fcvt.d.w a0,a1
         fcvt.w.d a1,a2,rtz
         fcvt.d.h a4,a5
         fcvt.h.d a5,a4
         fge.d a1,a2,a4";
    assert_eq!(
        hex(&text_for("rv32i_zdinx_zhinxmin", src)),
        "53 75 e6 02 43 7f 41 32 d3 75 16 40 53 86 05 42 53 85 05 d2 d3 15 06 c2 53 87 27 42 d3 77 17 44 d3 05 c7 a2"
    );
}

#[test]
fn fp_llvm_extensions() {
    let src = "fgtq.h a0,fa1,fa2
         fgeq.s a1,fa2,fa3
         fgtq.d a2,fa3,fa4
         fgeq.q a3,fa4,fa5
         fcvt.d.w fa2,a0,rup
         fcvt.s.h fa1,fa0,rtz
         fcvt.q.d fa0,fa1,dyn";
    assert_eq!(
        hex(&text_for("rv64iq_zfh_zfa", src)),
        "53 55 b6 a4 d3 c5 c6 a0 53 56 d7 a2 d3 c6 e7 a6 53 36 05 d2 d3 15 25 40 53 f5 15 46"
    );
}

#[test]
fn fp_mixed_half_quad() {
    let src = "fcvt.q.h ft1,ft2
         fcvt.h.q ft2,ft1,rtz";
    assert_eq!(
        hex(&text_for("rv64iq_zfhmin", src)),
        "d3 00 21 46 53 91 30 44"
    );
}

#[test]
fn fp_alternative_banks() {
    // The Z*inx forms use the same fields in a different register file.
    let ordinary = text_for("rv64iq_zfh", "fcvt.q.h f10,f12\nfneg.d f14,f15");
    let integer = text_for("rv64i_zqinx_zhinxmin", "fcvt.q.h a0,a2\nfneg.d a4,a5");
    assert_eq!(ordinary, integer);

    let src = "fli.h ft1,0x1p4";
    assert_eq!(
        text_for("rv64i_zfa_zvfh", src),
        text_for("rv64i_zfa_zfh", src)
    );
}

#[test]
fn fp_literal_slot_numbers() {
    let values = [
        "-1", "min", "0x1p-16", "0x1p-15", "0x1p-8", "0x1p-7", "0.0625", "0.125", "0.25",
        "0x1.4p-2", "0.375", "0x1.cp-2", "0.5", "0x1.4p-1", "0.75", "0x1.cp-1", "1.0", "0x1.4p+0",
        "1.5", "0x1.cp0", "2.0", "0x1.4p+1", "3", "4", "8.0", "0x10", "128.0", "0x1p8", "32768.0",
        "0x1p16", "inf", "nan",
    ];
    for (slot, value) in values.iter().enumerate() {
        let code = text_for("rv64i_zfa", &format!("fli.s f0,{value}"));
        let word = u32::from_le_bytes(code.try_into().unwrap());
        assert_eq!(word, 0xf010_0053 | (slot as u32) << 15, "{value}");
    }
}

#[test]
fn fp_extension_errors() {
    for (isa, src) in [
        ("rv32if", "flh ft1,(a0)"),
        ("rv64i_zfhmin", "fadd.h ft0,ft1,ft2"),
        ("rv64i_zfhmin", "fcvt.h.d ft1,ft2"),
        ("rv64id", "fcvt.d.h ft1,ft2"),
        ("rv64id_zfh", "fcvt.h.q ft1,ft2"),
        ("rv64iq", "fcvt.q.h ft1,ft2"),
        ("rv64id", "flq ft0,(a0)"),
        ("rv32iq", "fcvt.q.l ft1,a0"),
        ("rv64if", "fcvt.s.bf16 ft1,ft2"),
        ("rv64id", "fround.d ft1,ft2"),
        ("rv64i_zfa", "fli.d ft1,min"),
        ("rv64i_zfa_zfhmin", "fli.h ft1,inf"),
        ("rv64id_zfa", "fmvp.d.x ft1,a0,a1"),
        ("rv32iq_zfa", "fmvh.x.q a0,ft1"),
        ("rv64i_zfinx", "flw a0,(a1)"),
        ("rv64i_zfinx", "fmv.x.w a0,a1"),
        ("rv64i_zfinx", "fadd.s fa0,fa1,fa2"),
        ("rv64i_zfinx", "fadd.d a0,a1,a2"),
        ("rv64i_zhinxmin", "fadd.h a0,a1,a2"),
        ("rv64i_zhinxmin", "fcvt.h.d a0,a1"),
        ("rv64i_zdinx", "fcvt.d.h a0,a1"),
        ("rv32e_zfinx", "fadd.s a0,a1,x16"),
        ("rv32i_zdinx", "fadd.d a1,a2,a4"),
        ("rv32i_zdinx", "fadd.d a0,a1,a2"),
        ("rv32i_zdinx", "fadd.d a0,a2,a3"),
        ("rv32i_zdinx", "fnmadd.d a0,a2,a4,a5"),
        ("rv32i_zdinx", "fcvt.s.d a0,a1"),
        ("rv32i_zdinx", "fcvt.d.s a1,a0"),
        ("rv32i_zdinx", "fcvt.w.d a0,a1"),
        ("rv32i_zdinx", "fclass.d a0,a1"),
    ] {
        errors_for(isa, src);
    }
}

#[test]
fn fp_zfa_operands() {
    for literal in [
        "infinity",
        "+inf",
        "-inf",
        "0",
        "-0.0",
        "-2",
        "0.1",
        "3.25",
        "1.0000001",
        "1+1",
        "0x",
        "0x1..4p0",
        "0x1p-17",
        "0x1p9223372036854775808",
        "0x1.4p-9223372036854775808",
    ] {
        errors_for("rv64i_zfa", &format!("fli.s fa0,{literal}"));
    }
    for src in [
        "fcvtmod.w.d a0,fa0",
        "fcvtmod.w.d a0,fa0,rne",
        "fcvtmod.w.d a0,fa0,dyn",
        "fcvtmod.w.d a0,fa0,rtz,rtz",
        "fround.d ft1,ft2,nearest",
        "fli.s a0,1.0",
        "fmvp.q.x ft1,ft2,ft3",
    ] {
        errors_for("rv64iq_zfa", src);
    }
}

#[test]
fn symbol_access_preserves_the_address_register() {
    for src in [
        "lw zero,address",
        "sw a0,address,zero",
        "flh fa0,address,x0",
        "fsq fa0,address,zero",
    ] {
        assert!(errors_for("rv64iq_zfh", src).contains("nonzero scratch"));
    }
    assert_eq!(
        text_for("rv64iq_zfh", "flh ft1,address,t0\nfsq ft2,address,t1").len(),
        16
    );
}
