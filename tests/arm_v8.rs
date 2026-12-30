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

const FP16: &str = ".arch armv8.2-a\n.arch_extension fp16\n.fpu neon-fp-armv8\n";
const FP16FML: &str = ".arch armv8.2-a\n.arch_extension fp16fml\n.fpu neon-fp-armv8\n";

/// These bytes match GNU as and llvm-mc with +fullfp16,+fp16fml.
#[test]
fn half_precision_scalar_vector_and_widening_arithmetic() {
    let src = format!(
        "{FP16FML}\
        vadd.f16 s31,s18,s11\nvsub.f16 d31,d18,d11\nvabs.f16 q15,q8\n\
        vmov.f16 s0,#-0.5\nvcmpe.f16 s1,#0.0\nvins.f16 s31,s18\nvmovx.f16 s1,s31\n\
        vmul.f16 q15,q8,d7[3]\nvrinta.f16 s31,s18\nvcvta.s16.f16 q15,q8\n\
        vcvt.u16.f16 d31,d18,#16\nvcvt.f16.s32 s0,s0,#15\nvselvs.f16 s31,s18,s11\n\
        vfma.f16 q0,q1,q2\nvfmal.f16 d31,s18,s13[1]\nvfmsl.f16 q15,d18,d7[3]"
    );
    assert_eq!(
        hex(&text_for("arm", &src)),
        "25 f9 79 ee 8b fd 72 f2 60 e7 f5 f3 00 09 be ee c0 09 f5 ee c9 fa f0 fe \
        6f 0a f0 fe ef e9 d0 f3 49 f9 f8 fe 60 e0 f7 f3 32 fd f0 f3 e8 09 ba ee \
        25 f9 59 fe 54 0c 12 f2 3e f8 49 fe ff e8 52 fe"
    );
    assert_eq!(
        hex(&text_for("thumb", &src)),
        "79 ee 25 f9 72 ef 8b fd f5 ff 60 e7 be ee 00 09 f5 ee c0 09 f0 fe c9 fa \
        f0 fe 6f 0a d0 ff ef e9 f8 fe 49 f9 f7 ff 60 e0 f0 ff 32 fd ba ee e8 09 \
        59 fe 25 f9 12 ef 54 0c 49 fe 3e f8 52 fe ff e8"
    );
}

#[test]
fn half_precision_requires_an_extension_and_an_appropriate_unit() {
    for arch in ["arm", "thumb"] {
        for src in [
            ".fpu neon-fp-armv8\nvadd.f16 s0,s1,s2",
            ".fpu neon-fp-armv8\nvldr.16 s0,[r0]",
            ".arch armv8.2-a\n.arch_extension fp16\n.fpu softvfp\nvmov.f16 s0,#1.0",
            ".arch armv8.2-a\n.arch_extension fp16\n.fpu fp-armv8\nvadd.f16 q0,q1,q2",
        ] {
            errors_for(arch, src);
        }
        errors_for(arch, &format!("{FP16}vfmal.f16 q0,d1,d2"));
        for src in [
            "vfmal.f16 q0,d1,d8[0]",
            "vfmsl.f16 q0,d1,d0[4]",
            "vfmal.f16 d0,s1,s16[0]",
            "vfmal.f16 d0,s1,s2[2]",
            "vcvt.u16.f16 q0,q1,#17",
            "vmov.f16 s0,#0.0",
            "vmov.f16 q0,#1.0",
            "vrecpe.u16 q0,q1",
        ] {
            errors_for(arch, &format!("{FP16FML}{src}"));
        }
        let encode = |s| text_for(arch, &format!("{FP16}{s}"));
        assert_eq!(
            encode("vcvt.u16.f16 q0,q1,#0"),
            encode("vcvt.u16.f16 q0,q1")
        );
        assert_eq!(
            encode("vmov.f16 s1,#0x3f800000"),
            encode("vmov.f16 s1,#1.0")
        );
    }
}

#[test]
fn halfword_offsets_apply_to_memory_labels_and_pools() {
    for arch in ["arm", "thumb"] {
        let encode = |s| text_for(arch, &format!("{FP16}{s}"));
        let thumb = arch == "thumb";
        assert_eq!(
            hex(&encode(
                "vldr.16 s1,[r2,#-2]\nvstr.16 s31,[r0,#510]\nvldr.16 s0,lab\n.hword 0\nlab: .hword 0"
            )),
            if thumb {
                "52 ed 01 09 c0 ed ff f9 9f ed 01 09 00 00 00 00"
            } else {
                "01 09 52 ed ff f9 c0 ed 01 09 1f ed 00 00 00 00"
            }
        );
        assert_eq!(
            hex(&encode("vldr.16 s0,=0x3c00")),
            if thumb {
                "9f ed 00 09 00 3c 00 00"
            } else {
                "02 09 1f ed 00 3c 00 00"
            }
        );
        assert_eq!(
            encode("vldr.f16 s0,=0x3f800000"),
            encode("vmov.f16 s0,#1.0")
        );
        assert_eq!(
            encode("vldr.f16 d0,[r1,#4]"),
            text_for(arch, "vldr d0,[r1,#4]")
        );
        let padding = if thumb { 510 } else { 514 };
        let at_limit = text_for(
            arch,
            &format!("{FP16}vldr.16 s0,lab\n.space {padding}\nlab: .hword 0"),
        );
        assert_eq!(
            hex(&at_limit[..4]),
            if thumb { "9f ed ff 09" } else { "ff 09 9f ed" }
        );
        errors_for(
            arch,
            &format!(
                "{FP16}vldr.16 s0,lab\n.space {}\nlab: .hword 0",
                padding + 2
            ),
        );
        for src in [
            "vldr.16 s0,[r0,#1]",
            "vstr.f16 s0,[r0,#-512]",
            "vldr.16 s0,lab\n.byte 0\nlab: .byte 0",
        ] {
            errors_for(arch, &format!("{FP16}{src}"));
        }
    }
}
