//! ARM floating-point immediates. The bit patterns agree with GNU as
//! 2.47 and llvm-mc for all 256 encodable values in all four forms.
#![cfg(feature = "arm")]

mod common;
use common::*;
use std::fmt::Write;

/// Recover the numeric constant from each imm8, then assemble it. The
/// scalar sign is next to the exponent and the NEON sign is in the opcode.
#[test]
fn all_vfp_and_neon_float_constants() {
    for arch in ["arm", "thumb"] {
        let thumb = arch == "thumb";
        let neon = if thumb { 0xef80_0f10 } else { 0xf280_0f10 };
        for (mnemonic, opcode, sign_bit) in [
            ("vmov.f32 s0", 0xeeb0_0a00_u32, 19),
            ("vmov.f64 d16", 0xeef0_0b00, 19),
            ("vmov.f32 d0", neon, if thumb { 28 } else { 24 }),
            (
                "vmov.f32 q15",
                neon | 0x0040_e040,
                if thumb { 28 } else { 24 },
            ),
        ] {
            let mut source = String::new();
            let mut expected = Vec::new();
            for imm in 0..256u32 {
                let exponent = (imm >> 4 & 7) as i32;
                let power = if exponent < 4 {
                    exponent + 1
                } else {
                    exponent - 7
                };
                let fraction = f64::from(16 + (imm & 15)) / 16.0;
                let sign = if imm < 128 { 1.0 } else { -1.0 };
                let value = sign * fraction * 2_f64.powi(power);
                writeln!(source, "{mnemonic}, #{value:?}").unwrap();
                let word = opcode | ((imm >> 7) << sign_bit) | ((imm & 0x70) << 12) | (imm & 15);
                let word = if thumb { word.rotate_left(16) } else { word };
                expected.extend_from_slice(&word.to_le_bytes());
            }
            assert_eq!(text_for(arch, &source), expected, "{arch} {mnemonic}");
        }
    }
}

#[test]
fn scalar_constants_and_legacy_encodings() {
    for arch in ["arm", "thumb"] {
        let one = text_for(arch, "vmov.f32 s0, #1.0");
        for src in [
            "vmov.f32 s0, #1",
            "vmov s0, 1.",
            "vmov.f s0, #1e0",
            "vmov.f32 s0, #+1.0E+0",
            "vmov.f32 s0, #0x3f800000",
            "vmov.f32 s0, #2-1",
            "fconsts s0, #0x70",
            ".macro assign imm\nvmov.f32 s0,#\\imm\n.endm\nassign 1.0\n",
        ] {
            assert_eq!(text_for(arch, src), one, "{arch} {src}");
        }
        let half = text_for(arch, "vmov.f64 d0, #-.5");
        for src in [
            "vmov.f64 d0, #-5e-1",
            "vmov.f64 d0, #0xbf000000",
            "fconstd d0, #0xe0",
        ] {
            assert_eq!(text_for(arch, src), half, "{arch} {src}");
        }
    }
    assert_eq!(hex(&text_for("arm", "vmoveq.f32 s31,#1.0")), "00 fa f7 0e");
    assert_eq!(
        hex(&text_for("thumb", "it eq\nvmoveq.f32 s31,#1.0")),
        "08 bf f7 ee 00 fa"
    );
    errors_for("arm", "vmoveq.f32 q0, #1.0");
}

#[test]
fn vector_signed_zeros_and_scalar_comparisons() {
    let src = "vmov.f32 d0,#0.0\nvmov.f32 q3,#-0.0\nvcmp.f32 s1,#0.0\nvcmpe.f64 d15,#0.0";
    assert_eq!(
        hex(&text_for("arm", src)),
        "10 00 80 f2 50 66 80 f3 40 0a f5 ee c0 fb b5 ee"
    );
    assert_eq!(
        hex(&text_for("thumb", src)),
        "80 ef 10 00 80 ff 50 66 f5 ee 40 0a b5 ee c0 fb"
    );
}

#[test]
fn unencodable_and_malformed_constants() {
    for arch in ["arm", "thumb"] {
        for src in [
            "vmov.f32 s0, #0.0",
            "vmov.f64 d0, #-0.0",
            "vmov.f32 s0, #0x70",
            "vmov.f32 s0, #0.1",
            "vmov.f64 d0, #32.0",
            "vmov.f64 d0, #0x3ff0000000000000",
            "vmov.f32 q0, #1",
            "vmov.f32 q0, #-0",
            "vmov.f32 d0, #0.0625",
            "vmov.f32 d0, #1.0e-1000",
            "vmov.f32 s1, #",
            "vmov.f32 s0, #1.2.3",
            "vmov.f32 s0, #1.0e+",
            "vmov.f32 s0, #1.0, s1",
            "vmov.i32 q0, #1.0",
            "vcmp.f32 s0, #-0.0",
            "vcmp.f64 d0, #-0",
            "vcmpe.f64 d0, #0.5",
            "vcmp.f32 s0, #1e-1000",
            "fconsts s0, #1.0",
            "fconstd d0, #256",
            ".fpu vfpv2\nvmov.f32 s0, #1.0",
            ".fpu fpv4-sp-d16\nvmov.f64 d0, #1.0",
            ".fpu vfpv3\nvmov.f32 q0, #1.0",
        ] {
            errors_for(arch, src);
        }
    }
}
