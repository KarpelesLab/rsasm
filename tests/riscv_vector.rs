//! Vector 1.0 and Zv encodings checked against GNU as 2.47 and LLVM 22.
#![cfg(feature = "riscv")]

mod common;
use common::*;

#[test]
fn vector_configuration() {
    assert_eq!(
        hex(&text_for(
            "rv32iv",
            "vsetvl a0,a1,a2
         vsetvli a0,a1,e32,m2,ta,ma
         vsetvli zero,zero,e8,mf4
         vsetivli ra,31,e16,mf2,tu,ma
         vsetvli zero,a5,0x7ff
         vsetivli t1,0,0x3ff"
        )),
        "57 f5 c5 80 57 f5 15 0d 57 70 60 00 d7 f0 ff c8 57 f0 f7 7f 57 73 f0 ff"
    );
}

#[test]
fn vector_integer() {
    assert_eq!(
        hex(&text_for(
            "rv64i_zve32x",
            "vadd.vv v31,v3,v7
         vadd.vx v4,v7,a0,v0.t
         vadd.vi v4,v7,-16
         vmerge.vim v12,v1,15,v0
         vadc.vxm v12,v1,a3,v0
         vmadc.vvm v0,v4,v8,v0
         vwmacc.vv v8,v4,v2
         vnsrl.wi v1,v1,31,v0.t
         vredsum.vs v0,v8,v4,v0.t"
        )),
        "d7 8f 33 02 57 42 75 00 57 32 78 02 57 b6 17 5c 57 c6 16 40 57 00 44 44 57 24 22 f6 d7 b0 1f b0 57 20 82 00"
    );
}

#[test]
fn vector_mask() {
    assert_eq!(
        hex(&text_for(
            "rv32iv",
            "vmset.m v27
         vmmv.m v3,v27
         vmnot.m v1,v3
         vmsgtu.vv v0,v7,v3,v0.t
         vmsltu.vi v5,v8,0
         vmsgeu.vi v5,v8,0,v0.t
         vmslt.vi v2,v1,-15
         vmsge.vi v3,v2,16,v0.t
         vcpop.m a0,v8,v0.t"
        )),
        "d7 ad bd 7f d7 a1 bd 67 d7 a0 31 76 57 80 33 68 d7 02 84 66 d7 02 84 60 57 31 18 76 d7 b1 27 7c 57 25 88 40"
    );
}

#[test]
fn vector_floating() {
    assert_eq!(
        hex(&text_for(
            "rv32i_zve32f",
            "vfadd.vv v3,v4,v5
         vfmacc.vf v7,fa0,v31,v0.t
         vfneg.v v1,v2
         vfmv.f.s fa0,v14
         vfmv.s.f v7,fa1
         vfwcvt.f.f.v v4,v8
         vfncvt.rod.f.f.w v1,v1,v0.t"
        )),
        "d7 91 42 02 d7 53 f5 b1 d7 10 21 26 57 15 e0 42 d7 d3 05 42 57 12 86 4a d7 90 1a 48"
    );
}

#[test]
fn vector_memory() {
    assert_eq!(
        hex(&text_for(
            "rv64gcv",
            "vlseg4e32ff.v v28,(a1),v0.t
         vsoxseg2ei16.v v0,(a0),v5,v0.t
         vluxei64.v v5,0(a1),v8
         vssseg3e8.v v3,(a2),a3
         vl4re16.v v12,(a0)
         vs8r.v v16,(a1)
         vmv4r.v v20,v4
         vlm.v v0,(a0)"
        )),
        "07 ee 05 61 27 50 55 2c 87 f2 85 06 a7 01 d6 4a 07 56 85 62 27 88 85 e2 57 ba 41 9e 07 00 b5 02"
    );
}

#[test]
fn vector_ge() {
    assert_eq!(
        hex(&text_for(
            "rv64gcv",
            "vmsge.vx v4,v8,a1
         vmsge.vx v8,v12,a2,v0.t
         vmsgeu.vx v0,v8,a1,v0.t,v12
         vmsgeu.vx v4,v8,a1,v0.t,v12"
        )),
        "57 c2 85 6e 57 22 42 76 57 44 c6 6c 57 24 80 6e 57 c6 85 6a 57 20 06 62 57 c6 85 6a 57 26 06 62 57 22 40 62 57 22 c2 6a"
    );
}

#[test]
fn vector_variants() {
    assert_eq!(
        hex(&text_for(
            "rv64gcv_zvbb_zvbc_zvfbfwma_zvfbfmin",
            "vbrev8.v v3,v4,v0.t
         vror.vi v3,v4,63
         vwsll.vi v4,v1,31,v0.t
         vclmulh.vx v3,v4,a1
         vfncvtbf16.f.f.w v3,v4
         vfwmaccbf16.vf v3,fa0,v8"
        )),
        "d7 21 44 48 d7 b1 4f 56 57 b2 1f d4 d7 e1 45 36 d7 91 4e 4a d7 51 85 ee"
    );
}

#[test]
fn vector_dot_products() {
    assert_eq!(
        hex(&text_for(
            "rv64i_zvqwbdota16i",
            "vsetivli a0,5,e16alt,m2,ta,mu
         vqwbdotau.vv v16,v8,v31,56,v0.t"
        )),
        "57 f5 92 d4 77 88 ff b8"
    );
}

#[test]
fn vector_subset_requirements() {
    for (isa, source) in [
        ("rv64gc", "vsetvl a0,a1,a2"),
        ("rv32i_zve32f", "vle64.v v0,(a1)"),
        ("rv64i_zve32x", "vs8r.v v8,(a0)\nvl8re64.v v8,(a0)"),
        ("rv32iv", "vluxei64.v v8,(a1),v16"),
        ("rv32iv", "vsoxseg2ei64.v v8,(a1),v16"),
        ("rv64i_zve64x", "vfadd.vv v4,v8,v12"),
        ("rv64iv", "vror.vi v3,v4,5"),
        ("rv64iv_zvkb", "vclz.v v4,v8"),
        ("rv64iv", "vsetvli zero,zero,e8alt,m1,tu,mu"),
        ("rv64iv", "vmsge.vx v3,v4,a2,v0.t,v3"),
        ("rv64iv", "vmsge.vx v3,v4,a2,v0.t,v0"),
        ("rv64iv", "vmsge.vx v0,v4,a2,v0.t"),
        ("rv64iv_zvkb", "vror.vi v4,v8,64"),
        ("rv64i_zvqwbdota8i", "vqwbdotas.vv v16,v7,v31,0"),
        ("rv64i_zvqwbdota8i", "vqwbdotas.vv v16,v8,v31,9"),
    ] {
        errors_for(isa, source);
    }
}

#[test]
fn vector_operand_errors() {
    for source in [
        "vsetvli a0,a1,2048",
        "vsetivli a0,32,e8",
        "vsetivli a0,31,1024",
        "vsetvli a0,a1,e32,e16,m2",
        "vsetvli a0,a1,m2,e16",
        "vsetvli a0,a1,e32,m3",
        "vsetvli a0,a1,e32,m2,ma,tu",
        "vsetvli a0,a1,3,m2",
        "vsetvli a0,a1,e128",
        "vsetvli a0,a1,missing",
        "vadd.vv v1,v2,v32",
        "vadd.vv v01,v2,v3",
        "vadd.vv v1,v2,v3,v0",
        "vadd.vv v1,v2,v3,v1.t",
        "vadd.vv v1,v2,a0",
        "vadd.vi v1,v2,-17",
        "vadd.vi v1,v2,16",
        "vadd.vi v1,v2,label",
        "vadd.vi v1,v2,%lo(2)",
        "vmslt.vi v1,v2,-16",
        "vmsge.vi v1,v2,17",
        "vsll.vi v1,v2,32",
        "vmerge.vvm v1,v2,v3,v0.t",
        "vadc.vxm v1,v2,a0,v1",
        "vfadd.vf v1,v2,a0",
        "vle32.v v1,4(a0)",
        "vle32.v v1,%lo(0)(a0)",
        "vle32.v v1,(fa0)",
    ] {
        errors_for("rv64gcv", source);
    }
}

#[test]
fn vector_register_group_constraints() {
    for source in [
        "vadd.vv v0,v2,v3,v0.t",
        "vmerge.vim v0,v1,0,v0",
        "vwaddu.vv v4,v4,v5",
        "vwaddu.wv v4,v8,v4",
        "vrgather.vv v1,v2,v1",
        "vslideup.vx v4,v4,a1",
        "vcompress.vm v1,v2,v1",
        "viota.m v2,v2",
        "vmv4r.v v4,v5",
        "vs8r.v v4,(a0)",
        "vl4re64.v v6,(a0)",
        "vlseg3e32.v v30,(a0)",
        "vloxseg4ei16.v v4,(a0),v7",
    ] {
        errors_for("rv64gcv", source);
    }
}

#[test]
fn vector_cfi_register_numbers() {
    let frame = |first: &str, last: &str| {
        let src =
            format!(".cfi_startproc\n.cfi_offset {first},-16\n.cfi_offset {last},-8\n.cfi_endproc");
        let asm = assemble_for("rv64gcv", &src);
        assert!(!asm.diags.has_errors());
        section(&asm, ".eh_frame")
    };
    assert_eq!(frame("v0", "v31"), frame("96", "127"));
}
