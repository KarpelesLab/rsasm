//! A32 and T32 ARMv8 extension selection and encoding.
#![cfg(feature = "arm")]

mod common;
use common::*;

/// GNU as 2.47 and LLVM 22 agree on these encodings in both states.
#[test]
fn armv8_floating_point_and_simd() {
    let src = ".arch armv8-a\n.fpu crypto-neon-fp-armv8\n\
               vselvs.f32 s31,s18,s11\nvselgt.f64 d31,d18,d11\n\
               vmaxnm.f32 q15,q8,q5\nvminnm.f32 s1,s2,s3\nvmaxnm.f64 d1,d2,d3\n\
               vcvta.u32.f32 q15,q8\nvcvtn.s32.f64 s31,d18\n\
               vcvtp.s32.f32 d31,d18\nvcvtm.u32.f32 s1,s2\n\
               vrintx.f64 d31,d18\nvrintr.f32 s31,s18\nvrinta.f32 q15,q8\n\
               vrintz.f32 d31,d18\nvcvtb.f64.f16 d0,s1\nvcvtt.f16.f64 s1,d1\n\
               vmrs r0,mvfr2\naese.8 q15,q8\nsha256h.32 q15,q8,q5\nvmull.p64 q15,d18,d11";
    assert_eq!(
        hex(&text_for("arm", src)),
        "25 fa 59 fe 8b fb 72 fe da ef 40 f3 61 0a c1 fe 03 1b 82 fe \
        e0 e0 fb f3 e2 fb fd fe 22 f2 fb f3 41 0a ff fe 62 fb f7 ee 49 fa f6 ee \
        60 e5 fa f3 a2 f5 fa f3 60 0b b2 ee c1 0b f3 ee 10 0a f5 ee 20 e3 f0 f3 ca ec 40 f3 8b ee e2 f2"
    );
    assert_eq!(
        hex(&text_for("thumb", src)),
        "59 fe 25 fa 72 fe 8b fb 40 ff da ef c1 fe 61 0a 82 fe 03 1b \
        fb ff e0 e0 fd fe e2 fb fb ff 22 f2 ff fe 41 0a f7 ee 62 fb f6 ee 49 fa \
        fa ff 60 e5 fa ff a2 f5 b2 ee 60 0b f3 ee c1 0b f5 ee 10 0a f0 ff 20 e3 40 ff ca ec e2 ef 8b ee"
    );
}

#[test]
fn armv8_scalar_vector_and_unit_checks() {
    for arch in ["arm", "thumb"] {
        let scalar = ".fpu fpv5-sp-d16\nvrinta.f32 s31\nvseleq.f32 s0,s1,s2\nvcvta.u32.f32 s2";
        assert_eq!(text_for(arch, scalar).len(), 12);
        for src in [
            "vcvta.s32.f32 s0,s1",
            "vrintm.f32 q0,q1",
            ".fpu fpv5-sp-d16\nvrintp.f64 d0,d1",
            ".fpu fp-armv8\nvmaxnm.f32 d0,d1,d2",
            ".fpu fp-armv8\nvrinta.f32 q0,q1",
            ".fpu neon-fp-armv8\nvrintr.f32 q0,q1",
            ".fpu neon-fp-armv8\nvselne.f32 s0,s1,s2",
            ".fpu neon-fp-armv8\naese.8 q0,q1",
            ".fpu crypto-neon-fp-armv8\naese.8 d0,d1",
        ] {
            errors_for(arch, src);
        }
        for (short, long) in [
            ("vrintx.f64 d31", "vrintx.f64 d31,d31"),
            ("vrinta.f32 q15", "vrinta.f32 q15,q15"),
            ("vcvta.u32.f32 s1", "vcvta.u32.f32 s1,s1"),
            ("vminnm.f32 s1,s2", "vminnm.f32 s1,s1,s2"),
        ] {
            let encode = |s| text_for(arch, &format!(".fpu neon-fp-armv8\n{s}"));
            assert_eq!(encode(short), encode(long), "{short}");
        }
    }
}

#[test]
fn crc32_is_separate_from_the_floating_point_unit() {
    let src = ".arch armv8-a\n.arch_extension crc\n.fpu softvfp\n\
               crc32h r12,r1,r9\ncrc32cw r3,r5";
    assert_eq!(hex(&text_for("arm", src)), "49 c0 21 e1 45 32 45 e1");
    assert_eq!(hex(&text_for("thumb", src)), "c1 fa 99 fc d5 fa a5 f3");
    for arch in ["arm", "thumb"] {
        errors_for(arch, ".arch armv8-a\ncrc32b r0,r1,r2");
        errors_for(
            arch,
            &format!("{src}\n.arch_extension nocrc\ncrc32b r0,r1,r2"),
        );
        errors_for(arch, &format!("{src}\ncrc32b r0,r1,pc"));
        assert_eq!(text_for(arch, &format!("{src}\ncrc32w r0,sp,r1")).len(), 12);
    }
    errors_for("arm", &format!("{src}\ncrc32beq r0,r1,r2"));
}
