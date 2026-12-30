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
