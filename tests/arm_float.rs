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

#[test]
fn literal_loads_follow_the_selected_unit_and_width() {
    for arch in ["arm", "thumb"] {
        for ins in ["vldr s0, =1", "vldr d0, =0", "vldr s0, =0x3f800000"] {
            errors_for(arch, &format!(".fpu softvfp\n{ins}"));
        }
        let thumb = arch == "thumb";
        for (src, arm, t32) in [
            (
                ".fpu vfpv2\nvldr s0, =0x3f800000",
                "01 0a 1f ed 00 00 80 3f",
                "9f ed 00 0a 00 00 80 3f",
            ),
            (
                ".fpu vfpv3-d16\nvldr d0, =0x3ff0000000000000",
                "00 0b b7 ee",
                "b7 ee 00 0b",
            ),
            (
                ".fpu vfpv3\nvldr d0, =0",
                "00 0b 9f ed 00 00 00 00 00 00 00 00 00 00 00 00",
                "9f ed 01 0b 00 00 00 00 00 00 00 00 00 00 00 00",
            ),
            (
                ".fpu fpv4-sp-d16\nvldr d0, =0x3ff0000000000000",
                "00 0b 9f ed 00 00 00 00 00 00 00 00 00 00 f0 3f",
                "9f ed 01 0b 00 00 00 00 00 00 00 00 00 00 f0 3f",
            ),
        ] {
            assert_eq!(
                hex(&text_for(arch, src)),
                if thumb { t32 } else { arm },
                "{arch} {src}"
            );
        }
    }
    errors_for("thumb", "vldr.n d0, =0");
}

#[test]
fn d16_profiles_do_not_have_the_high_register_bank() {
    for arch in ["arm", "thumb"] {
        for src in [
            "vadd.f64 d0,d1,d16",
            "vmov.f64 d16,#1.0",
            "fconstd d31,#0",
            "vldr d16,=0x3ff0000000000000",
            "vstr d16,[r0]",
            "vmov.32 d16[0],r0",
            "vmov r1,r2,d16",
            "vpush {d15-d16}",
            "vpop {q8}",
            "vldm r0!,{q7-q8}",
            "vstm r2,{d16}",
        ] {
            let e = errors_for(arch, &format!(".fpu vfpv3-d16\n{src}"));
            assert!(e.contains("d0-d15"), "{e}");
            assert_eq!(
                text_for(arch, &format!(".fpu vfpv3\n{src}")).len(),
                4,
                "{src}"
            );
        }
        for src in [
            "vmov.f32 s31, #1.0",
            "vmov r1,r2,d15",
            "vpush {s0-s31}",
            "vpush {q0-q7}",
        ] {
            assert_eq!(
                text_for(arch, &format!(".fpu fpv4-sp-d16\n{src}")).len(),
                4,
                "{src}"
            );
        }
    }
}

#[test]
fn vector_transfer_count_is_measured_in_d_registers() {
    for arch in ["arm", "thumb"] {
        for (alias, canonical) in [
            ("vldm r0!, {q8-q15}", "vldmia r0!, {d16-d31}"),
            ("vstm r1!, {s0-s31}", "vstmia r1!, {s0-s31}"),
            ("vpush {q0-q7}", "vpush {d0-d15}"),
            ("vpush {q7-q7}", "vpush {d14-d15}"),
            ("vpop {q1,q2}", "vpop {d2-d5}"),
        ] {
            assert_eq!(
                text_for(arch, alias),
                text_for(arch, canonical),
                "{arch} {alias}"
            );
        }
        for src in [
            "vpush {d0-d16}",
            "vpop {q7-q15}",
            "vldm r0!, {q0-q8}",
            "vstm r1, {d1-d17}",
        ] {
            let e = errors_for(arch, src);
            assert!(e.contains("at most 16"), "{e}");
        }
    }
}
