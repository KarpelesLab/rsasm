//! Thumb M-profile features. The selector encodings match GNU as 2.47.
#![cfg(feature = "arm")]

mod common;
use common::*;

#[test]
fn m_profile_registers_follow_architecture_and_cpu_selection() {
    for (src, bytes) in [
        (
            ".arch armv6-m\nmrs r0,ipsr\nmsr control,r2",
            "ef f3 05 80 82 f3 14 88",
        ),
        (
            ".arch armv7-m\nmrs r8,basepri\nmsr basepri_max,r11",
            "ef f3 11 88 8b f3 12 88",
        ),
        (
            ".arch armv7e-m\nmsr iapsr_nzcvqg,r4\nmsr xpsr_g,r2",
            "84 f3 01 8c 82 f3 03 84",
        ),
        (
            ".cpu cortex-m4\nmrs r12,IPSR\nmsr apsr_g,r1",
            "ef f3 05 8c 81 f3 00 84",
        ),
        (
            ".arch armv8-m.base\nmrs r0,msplim\nmsr msp_ns,r1",
            "ef f3 0a 80 81 f3 88 88",
        ),
        (
            ".arch armv8-m.main\nmrs r1,basepri_ns\nmsr msplim_ns,r1",
            "ef f3 91 81 81 f3 8a 88",
        ),
        (
            ".arch armv8.1-m.main\n.arch_extension pacbti\nmrs r1,pac_key_p_0\nmsr pac_key_p_3_ns,r2",
            "ef f3 20 81 82 f3 a3 88",
        ),
    ] {
        assert_eq!(hex(&text_for("thumb", src)), bytes, "{src}");
    }
}

#[test]
fn m_profile_read_and_write_masks_are_distinct() {
    for (selector, name) in ["apsr", "iapsr", "eapsr", "xpsr"].iter().enumerate() {
        let src = format!(
            ".arch armv7e-m\nmrs r0,{name}\nmsr {name}_nzcvq,r1\nmsr {name}_g,r2\nmsr {name}_gnzcvq,r3"
        );
        let n = selector as u8;
        assert_eq!(
            text_for("thumb", &src),
            [
                0xef, 0xf3, n, 0x80, 0x81, 0xf3, n, 0x88, 0x82, 0xf3, n, 0x84, 0x83, 0xf3, n, 0x8c
            ]
        );
    }
    assert_eq!(
        text_for("thumb", ".arch armv7-m\nmrs r0,psr"),
        text_for("thumb", ".arch armv7-m\nmrs r0,xpsr")
    );
}

#[test]
fn m_profile_rejects_unavailable_banks_and_invalid_masks() {
    for src in [
        "mrs r0,ipsr",
        ".arch armv6-m\nmrs r1,basepri",
        ".arch armv7-m\nmsr msp_ns,r0",
        ".arch armv7-m\nmrs r0,msplim",
        ".arch armv8-m.base\nmsr faultmask,r0",
        ".arch armv8-m.base\nmrs r0,basepri_ns",
        ".arch armv8.1-m.main\nmrs r0,pac_key_p_0",
        ".arch armv7-m\nmrs r0,cpsr",
        ".arch armv7-m\nmsr spsr_f,r0",
        ".arch armv7-m\nmrs r0,apsr_nzcvq",
        ".arch armv7-m\nmsr apsr_g,r0",
        ".arch armv7-m\nmsr msp,#1",
        ".arch armv7-m\nmrs pc,msp",
        ".arch armv7e-m\nmsr xpsr_,r0",
        ".arch armv7e-m\nmsr iapsr_nzcv,r0",
        ".arch armv7e-m\nmsr xpsr_gg,r0",
        ".arch armv7e-m\nmsr iepsr_g,r0",
        ".arch armv7e-m\nmsr apsr_nzcvqq,r0",
        ".arch armv7e-m\nmsr eapsr_nzcvq,sp",
    ] {
        errors_for("thumb", src);
    }
    errors_for("arm", "msr apsr_nzcvqgq,r0");
}

#[test]
fn security_and_context_transfers() {
    let src = ".arch armv8-m.base\nbxns lr\nbxns sp\nblxns r0\nsg\ntt r2,r3\nttt r1,sp\ntta r0,lr\nttat r0,r2\n\
    .arch armv8-m.main\n.fpu softvfp\nvlstm sp\nvlldm r4";
    assert_eq!(
        hex(&text_for("thumb", src)),
        "74 47 6c 47 84 47 7f e9 7f e9 43 e8 00 f2 4d e8 40 f1 4e e8 80 f0 42 e8 c0 f0 2d ec 00 0a 34 ec 00 0a"
    );
    assert_eq!(
        hex(&text_for("thumb", ".arch armv8-m.main\nit eq\nbxnseq lr")),
        "08 bf 74 47"
    );
    for src in [
        ".arch armv7-m\nsg",
        ".arch armv8-m.base\nvlstm r4",
        ".arch armv8-m.main\ntt r0,pc",
        ".arch armv8-m.main\nbxns pc",
        ".arch armv8-m.main\nitt eq\nblxnseq r1\nmoveq r0,r1",
    ] {
        errors_for("thumb", src);
    }
    errors_for("arm", "vlldm r4");
}

#[test]
fn m_profile_floating_point_and_vector_system_registers() {
    let header = ".arch armv8.1-m.main\n.fpu softvfp\n";
    let src = format!(
        "{header}vmrs r1,fpcxtns\n.arch_extension mve\nvmrs r0,fpscr_nzcvqc\n\
        vmrs r1,p0\nvmsr fpcxt_s,r2\nvmsr vpr,r0\nvmrs r0,fpscr\nvmsr fpscr,r0"
    );
    assert_eq!(
        hex(&text_for("thumb", &src)),
        "fe ee 10 1a f2 ee 10 0a fd ee 10 1a ef ee 10 2a ec ee 10 0a f1 ee 10 0a e1 ee 10 0a"
    );
    errors_for("thumb", &format!("{header}vmrs r1,p0"));
    errors_for("thumb", ".arch armv8-m.main\nvmrs r0,fpcxt_ns");
    errors_for("thumb", ".arch armv8.1-m.main\nvmrs sp,vpr");
}

#[test]
fn pacbti_hints_and_general_register_forms() {
    let head = ".arch armv8.1-m.main\n";
    let src = format!(
        "{head}pac r12,lr,sp\naut ip,r14,r13\nbti\npacbti r12,lr,sp\n\
        .arch_extension pacbti\npacg r0,r1,r2\nautg r1,r2,r3\nbxaut r0,lr,sp"
    );
    assert_eq!(
        hex(&text_for("thumb", &src)),
        "af f3 1d 80 af f3 2d 80 af f3 0f 80 af f3 0d 80 61 fb 02 f0 52 fb 03 1f 5e fb 1d 0f"
    );
    for invalid in [
        "pac r11,lr,sp",
        "aut r12,sp,lr",
        "pacbti r12,lr,r0",
        "pacg r0,r1,r2",
        "autg r0,r1,r2",
        "bxaut r1,lr,sp",
    ] {
        errors_for("thumb", &format!("{head}{invalid}"));
    }
    errors_for("thumb", ".arch armv8-m.main\nbti");
}
