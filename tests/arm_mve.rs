//! ARMv8.1-M MVE encodings cross-checked with GNU as 2.47 and LLVM 22.
#![cfg(feature = "arm")]

mod common;
use common::*;

const MVE: &str = ".arch armv8.1-m.main\n.arch_extension mve";
const FP: &str = ".arch armv8.1-m.main\n.arch_extension mve.fp";

fn bytes(arch: &str, src: &str) -> String {
    hex(&text_for("thumb", &format!("{arch}\n{src}"))).replace(' ', "")
}

fn rejects(arch: &str, src: &str) {
    errors_for("thumb", &format!("{arch}\n{src}"));
}

#[test]
fn integer_registers_shifts_and_reductions() {
    for (src, expected) in [
        ("vadd.i8 q7,q5,q6", "0aef4ce8"),
        ("vadd.s16 q1,q2,r12", "15ee4c2f"),
        ("vhsub.u32 q1,q2,r4", "24fe443f"),
        ("vmla.i32 q0,q3,r5", "27ee450e"),
        ("vrmulh.s8 q7,q5,q6", "0bee0dfe"),
        ("vqdmullt.s32 q7,q5,q6", "3afe0dff"),
        ("vqdmladhx.s16 q3,q1,q4", "12ee087e"),
        ("vqrshl.u32 q1,q2,q3", "26ff5425"),
        ("vqmovunt.s32 q1,q2", "35ee853e"),
        ("vrev64.32 q3,q4", "b8ff4860"),
        ("vdup.16 q6,lr", "acee30eb"),
        ("vaddva.u16 lr,q7", "f5fe2eef"),
        ("vaddlva.s32 lr,r9,q1", "c9ee22ef"),
        ("vmladavax.s32 r2,q4,q7", "f9ee2e3e"),
        ("vrmlsldavhax.s32 r12,r1,q2,q6", "84fe2dde"),
        ("vmlaldav.s16 r14,r11,q1,q2", "d2ee04ee"),
        ("vcmp.s16 ge,q1,q2", "13fe041f"),
        ("vcmp.u8 hi,q7,zr", "0ffeef0f"),
        ("vctp.64 lr", "3ef001e8"),
        ("vadd.w.i16 q0,q1,q2", "12ef4408"),
        ("vadd.i8 q0,q1", "00ef4208"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
}

#[test]
fn floating_point_vectors_need_mve_fp() {
    for (src, expected) in [
        ("vadd.f16 q7,q5,q6", "1aef4ced"),
        ("vfma.f32 q1,q7,r12", "3fee4c2e"),
        ("vmaxnmav.f16 r11,q3", "ecfe06bf"),
        ("vrintx.f32 q4,q2", "baffc484"),
    ] {
        assert_eq!(bytes(FP, src), expected, "{src}");
        assert_eq!(bytes(".cpu cortex-m55", src), expected, "{src}");
        rejects(MVE, src);
        rejects(".arch armv8.1-m.main\n.arch_extension fp", src);
    }
    rejects(MVE, "vcmp.f16 le,q1,r4");
    rejects(".arch armv8.1-m.main", "vadd.i8 q0,q1,q2");
    rejects(".cpu cortex-m55\n.arch_extension nomve", "vpst");
}

#[test]
fn register_constraints_and_operand_types() {
    for src in [
        "vadd.i8 q8,q1,q2",
        "vadd.i16 q1,q2,q3[1]",
        "vadd.i32 q0,q1!,q2",
        "vadd.n.i8 q0,q1,q2",
        "vadd.i16.w q0,q1,q2",
        "vadd.i64 q0,q1,q2",
        "vadd.f64 q1,q2,q3",
        "vadd.i8 q0,d0,q1",
        "vdup.8 q7,sp",
        "vctp.8 pc",
        "vaddva.s8 r1,q3",
        "vaddlv.u32 r2,r2,q3",
        "vmlaldav.s16 r2,sp,q1,q2",
        "vrev64.8 q3,q3",
        "vmullt.u32 q2,q1,q2",
        "vqdmullb.s32 q7,q7,r12",
        "vcmp.s16 eq,q1,q2",
        "vcmp.u32 lo,q0,zr",
        "vcmp.i16 ge,q1,r0",
        "vcmp.i8 eq,q1,pc",
        "it eq\nvadd.i8 q0,q1,q2",
    ] {
        rejects(FP, src);
    }
}

#[test]
fn vpt_uses_relative_changes_in_polarity() {
    for (suffix, word) in [
        ("", "71fe4d0f"),
        ("t", "31fe4d8f"),
        ("e", "71fe4d8f"),
        ("tt", "31fe4d4f"),
        ("te", "31fe4dcf"),
        ("et", "71fe4dcf"),
        ("ee", "71fe4d4f"),
        ("ttt", "31fe4d2f"),
        ("tte", "31fe4d6f"),
        ("tet", "31fe4def"),
        ("tee", "31fe4daf"),
        ("ett", "71fe4daf"),
        ("ete", "71fe4def"),
        ("eet", "71fe4d6f"),
        ("eee", "71fe4d2f"),
    ] {
        let mut src = format!("vpst{suffix}");
        for slot in format!("t{suffix}").chars() {
            src.push_str(&format!("\nvadd{slot}.i32 q0,q1,q2"));
        }
        src.push_str("\nvadd.i32 q0,q1,q2");
        let expected = format!("{word}{}", "22ef4408".repeat(2 + suffix.len()));
        assert_eq!(bytes(MVE, &src), expected, "{src}");
    }
}

#[test]
fn predication_on_comparisons_cde_and_across_sections() {
    for (src, expected) in [
        (
            "vptte.s16 ge,q1,q2\nvaddt.i32 q0,q1,q2\nvsubt.i32 q1,q2,q3\nvmule.i32 q4,q5,r6",
            "13fe04df22ef440824ff46282bee669e",
        ),
        (
            ".arch_extension cdecp7\nvpste\nvcx2at p7,q0,q5,#1\nvcx3e p7,q0,q2,q1,#7",
            "71fe4d8f30fc5a07b4ec5207",
        ),
        (
            "vpstet\nvaddt.i8 q2,q1,q3\nvcmpe.u32 hi,q4,q7\nvctpt.8 r12",
            "71fe4dcf02ef464829fe8f0f0cf001e8",
        ),
        (
            "vpstte\nvcmpt.f32 lt,q7,q2\nvpselt q0,q1,q2\nvfmae.f16 q0,q1,r2",
            "31fe4dcf3fee841f33fe050f33fe420e",
        ),
        (
            "vpst\n.data\n.byte 0\n.text\nvaddt.i32 q0,q1,q2",
            "71fe4d0f22ef4408",
        ),
    ] {
        assert_eq!(bytes(FP, src), expected, "{src}");
    }
    for src in [
        "vaddt.i8 q0,q1,q2",
        "vpst\nvadd.i8 q0,q1,q2",
        "vpste\nvaddt.i8 q0,q1,q2\nvaddt.i8 q0,q1,q2",
        "vpst\nvpst",
        "vpst\nnop",
        "vpst\nvaddt.f32 s0,s1,s2",
        "vpsttttt",
        "vpt.f32 hs,q0,q2",
        "vpt.i16 eq,q0,q2\nvpsele q1,q2,q3",
    ] {
        rejects(FP, src);
    }
}

#[test]
fn scalar_shifts_include_long_pairs_and_saturation() {
    for (src, expected) in [
        ("asrl r2,r11,#32", "52ea2f0b"),
        ("lsll lr,r7,r0", "5eea0d07"),
        ("lsrl r0,r3,#31", "50eadf73"),
        ("sqrshrl r2,r3,#48,r5", "53eaad53"),
        ("uqrshll r8,r1,#64,lr", "59ea0de1"),
        ("sqrshr r2,r5", "52ea2d5f"),
        ("uqshl lr,#32", "5eea0f0f"),
        ("it eq\nurshreq r2,#1", "08bf52ea5f0f"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
        rejects(".arch armv8.1-m.main", src);
    }
    for src in [
        "asrl r2,r3,#0",
        "asrl r2,r3,#33",
        "asrl r1,r3,r5",
        "lsll r2,r4,#5",
        "lsrl r2,sp,#5",
        "lsrl r2,r3,r5",
        "sqrshrl r2,r3,#64,r3",
        "sqrshr r2,r2",
        "uqrshll r2,r3,#48,r2",
        "uqrshll r2,r3,#40,r5",
        "uqrshl r2,#12",
        "sqshll r4,r5,r6",
        "urshr sp,#1",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn left_right_widening_and_narrowing_shifts() {
    for (src, expected) in [
        ("vshl.s8 q0,q1,#7", "8fef5205"),
        ("vshllt.u16 q0,q1,#16", "35fe031e"),
        ("vshllb.s8 q0,q1,#7", "afee420f"),
        ("vshr.u16 q0,q1,#16", "90ff5200"),
        ("vshrnb.i16 q0,q1,#1", "8feec30f"),
        ("vqrshrunt.s32 q4,q7,#16", "90fece9f"),
        ("vshlc q0,r4,#32", "a0eec40f"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vshl.i8 q0,q1,#8",
        "vshllb.s8 q0,q1,#0",
        "vshllt.u16 q0,q1,#17",
        "vshr.u32 q0,q1,#0",
        "vshr.s8 q0,q1,#9",
        "vqrshrnt.u16 q1,q2,#9",
        "vshlc q1,r2,#33",
        "vshlc q1,r2,#0",
        "vsli.32 q0,q1,#32",
        "vsri.32 q0,q1,#-1",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn duplicate_strides_rotations_and_conversions() {
    for (src, expected) in [
        ("vddup.u16 q0,lr,#4", "1feeee1f"),
        ("viwdup.u8 q0,r2,r5,#8", "03eee50f"),
        ("vcadd.s8 q0,q1,q2,#270", "02fe041f"),
        ("vhcadd.s32 q0,q0,q1,#90", "20ee020f"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for (src, expected) in [
        ("vcmla.f16 q0,q1,q2,#180", "22fd4408"),
        ("vcmul.f32 q0,q1,q2,#90", "32fe050e"),
        ("vcvt.u16.f16 q0,q1,#16", "b0ff520d"),
        ("vcvt.f32.s32 q1,q7,#32", "a0ef5e2e"),
        ("vcvtt.f32.f16 q6,q0", "3ffe01de"),
        ("vcvtn.u32.f32 q7,q5", "bbffcae1"),
        (
            "vpste\nvcvtt.f16.s16 q0,q1\nvcvtte.f16.f32 q0,q1",
            "71fe4d8fb7ff42063fee031e",
        ),
    ] {
        assert_eq!(bytes(FP, src), expected, "{src}");
        rejects(MVE, src);
    }
    for src in [
        "vddup.u8 q0,r3,#2",
        "vidup.u16 q0,r0,#3",
        "viwdup.u32 q0,r0,r4,#1",
        "vcadd.i16 q1,q2,q3,#0",
        "vhcadd.s32 q1,q2,q1,#90",
        "vcmul.f32 q1,q2,q1,#0",
        "vcmla.f16 q1,q1,q1,#360",
        "vcvt.f16.s16 q0,q1,#17",
        "vcvt.u32.f32 q0,q1,#0",
        "vcvt.s32.f16 q0,q1",
    ] {
        rejects(FP, src);
    }
}

#[test]
fn modified_immediates_use_shared_vector_encodings() {
    for (src, expected) in [
        ("vmov.i32 q7,#0x12ff", "81ef52ec"),
        ("vmov.i64 q0,#0xff00ff0000ff00ff", "82ff750e"),
        ("vmov.f32 q1,#-1.9375", "87ff5f2f"),
        ("vmov.f32 q1,#-0.0", "80ff5026"),
        ("vmvn.i16 q3,#0x1ff", "87ff5e6a"),
        ("vorr.i32 q0,#0xff000000", "87ff5f07"),
        ("vbic.i16 q4,#0x1200", "81ef728b"),
        ("vand.i16 q7,#0xff", "87ff7feb"),
        ("vorn.i32 q3,#0xffffff00", "87ff5f61"),
        (
            "vpste\nvmovt.i32 q7,#0x12ff\nvbice.i16 q4,#0x1200",
            "71fe4d8f81ef52ec81ef728b",
        ),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vmov.f16 q0,#1.0",
        "vmov.f32 q0,#2",
        "vmov.i8 q0,#256",
        "vmov.i32 q0,#0x12345678",
        "vmov q0,#0",
        "vorr.i8 q0,#0",
        "vbic.i32 q0,#0xabcd",
        "vand.i32 q0,#0x12345678",
        "vmvn.i16 q0,#symbol",
    ] {
        rejects(FP, src);
    }
}

#[test]
fn lane_transfers_use_it_conditions_and_distinct_index_fields() {
    for (src, expected) in [
        ("vmov.8 q7[15],lr", "6fee70eb"),
        ("vmov.s16 r11,q7[7]", "3fee70bb"),
        ("vmov.u8 lr,q7[15]", "ffee70eb"),
        ("vmov r8,r3,q2[3],q2[1]", "03ec184f"),
        ("vmov q7[2],q7[0],r3,r3", "13ec03ef"),
        ("it eq\nvmoveq.u16 r0,q4[5]", "08bf99ee700b"),
        ("it eq\nvmoveq r0,r1,q0[2],q0[0]", "08bf01ec000f"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vmov.8 q0[16],r0",
        "vmov.16 q0[8],r0",
        "vmov.32 q0[4],r0",
        "vmov.16 r0,q1[2]",
        "vmov.s8 r0,q8[0]",
        "vmov.u8 sp,q7[0]",
        "vmov q0[1],q0[3],r0,r1",
        "vmov q0[2],q1[0],r0,r1",
        "vmov r0,r0,q0[2],q0[0]",
        "vpst\nvmovt.8 q1[4],r2",
        "it eq\nvmovne.32 r0,q0[1]",
        "vmov.n q0[0],r0",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn integer_mve_has_scalar_transfers_without_floating_point_arithmetic() {
    for (src, expected) in [
        ("vldmia.32 r2!,{s16}", "b2ec018a"),
        ("vldmia r2!,{d0-d7}", "b2ec100b"),
        ("vpush {s0-s1}", "2ded020a"),
        ("vldr s0,[r1]", "91ed000a"),
        ("vstr d7,[sp]", "8ded007b"),
        ("vmov r0,s4", "12ee100a"),
        ("vmov r0,r1,d2", "51ec120b"),
        ("vmov s0,s1,r2,r3", "43ec102a"),
        ("vmov.f16 s0,r1", "00ee1019"),
        ("vmov.f32 s2,s4", "b0ee421a"),
        ("vmov d0,d2", "b0ee420b"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
        rejects(".arch armv8.1-m.main", src);
    }
    for src in [
        "vmov.f32 s0,#1.0",
        "vadd.f32 s0,s1,s2",
        "vadd.i8 d0,d1,d2",
        "vmov d16,r0,r1",
        "vpush {d15-d16}",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn contiguous_loads_and_stores_scale_the_memory_element() {
    for (src, expected) in [
        ("vstrb.16 q7,[r0,#-127]!", "20edffee"),
        ("vldrh.u32 q2,[r7],#254", "bffc7f4f"),
        ("vldrh.s32 q5,[r7],#-254", "3fec7faf"),
        ("vldrw.f32 q6,[sp,#-508]", "1ded7fdf"),
        ("vstrw.32 q3,[lr],#16", "aeec047f"),
        ("vldrw.u32 q0,[r0,#-0]", "90ed001f"),
        ("vldrw.u32 q0,[r0,#(4 * 127)]", "90ed7f1f"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vldrw.u32 q0,[r0,#510]",
        "vldrw.u32 q0,[r0,#-512]",
        "vldrh.s32 q1,[r0],#-255",
        "vldrb.u8 q0,[r0,#128]",
        "vstrb.32 q0,[r8]",
        "vldrh.u32 q0,[r9]",
        "vldrb.16 q0,[r1]",
        "vldrb.s64 q0,[r1]",
        "vldrd.u64 q0,[r1]",
        "vstrh.8 q1,[r0]",
        "vstrw.32 q0,[sp],#16",
        "vldrw.u32 q0,[pc]",
        "vldrw.u32 q0,[r0,#0],#4",
        "vldrw.u32 q0,[r0!]!",
        "vldrw.u32 q0,[r0,#symbol]",
    ] {
        rejects(MVE, src);
    }
    rejects(".arch armv8.1-m.main", "vldrw.u32 q1,[r0]");
}

#[test]
fn gather_scatter_and_predication() {
    for (src, expected) in [
        ("vldrb.u8 q7,[r2,q1]", "92fc02ee"),
        ("vldrh.s32 q3,[r9,q2,uxtw #1]", "99ec156f"),
        ("vldrd.u64 q4,[sp,q7,uxtw #3]", "9dfcdf8f"),
        ("vstrw.32 q0,[q0,#508]!", "a0fd7f1e"),
        ("vldrd.u64 q5,[q3,#-1016]!", "36fd7fbf"),
        ("vstrd.64 q2,[r0,q1,uxtw #3]", "80ecd34f"),
        (
            "vpste\nvldrbt.u16 q0,[r0],#8\nvstrbe.16 q1,[r4,q5]",
            "71fe4d8fb0fc880e84ec8a2e",
        ),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vldrw.32 q0,[r1,q0]",
        "vldrd.u64 q4,[q4,#8]!",
        "vldrh.16 q0,[q1]",
        "vldrw.32 q0,[q1],#4",
        "vldrw.32 q0,[q1,q2]",
        "vldrw.32 q0,[r1,q2]!",
        "vldrw.32 q0,[r1,q2,uxtw #3]",
        "vldrd.u64 q0,[r1,q2,lsl #3]",
        "vldrd.u64 q0,[q1,#1024]",
        "vstrd.64 q0,[q1,#-4]",
        "vstrw.32 q2,[r0,q8]",
        "vstrw.32 q2,[r0,r1]",
        "vldrb.s16 q0,[r0,q1[0]]",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn interleaved_structure_transfers() {
    for (src, expected) in [
        ("vld21.8 {q6,q7},[sp]", "9dfc20de"),
        ("vst42.16 {q3,q4,q5,q6},[r10]!", "aafcc17e"),
        ("vld43.32 {q4,q5,q6,q7},[lr]!", "befc619f"),
        ("vld20.8 {q0-q1},[r0]", "90fc001e"),
    ] {
        assert_eq!(bytes(MVE, src), expected, "{src}");
    }
    for src in [
        "vst20.8 {q0,q2},[r0]",
        "vld21.16 {q7,q8},[r0]",
        "vld40.32 {q0,q1},[r0]",
        "vld20.8 {q0-q1[0]},[r0]",
        "vld20.8 {q0,q1},[r0,#1]",
        "vst41.32 {q0-q3},[sp]!",
        "vld44.32 {q0-q3},[r0]",
        "vst42.64 {q0-q3},[r0]",
        "vpst\nvld20t.8 {q0,q1},[r0]",
    ] {
        rejects(MVE, src);
    }
}

#[test]
fn warn_on_incomplete_written_blocks_in_active_and_suspended_sections() {
    let src = format!("{MVE}\nvpste\nvaddt.i32 q0,q1,q2\n.section .text.other,\"ax\"\nit ne");
    let asm = assemble_for("thumb", &src);
    let warning = asm.diags.render(&asm.sm, false);
    assert!(!asm.diags.has_errors(), "{warning}");
    assert!(
        warning.contains("section `.text` ends with an open VPT/VPST block"),
        "{warning}"
    );
    assert!(
        warning.contains("section `.text.other` ends with an open IT block"),
        "{warning}"
    );
    let asm = assemble_for(
        "thumb",
        &format!("{src}\nmovne r0,r1\n.text\nvsube.i32 q0,q1,q2"),
    );
    assert_eq!(asm.diags.render(&asm.sm, false), "");
}
