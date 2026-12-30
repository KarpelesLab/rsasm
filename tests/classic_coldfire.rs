//! ColdFire MAC and EMAC encodings from the ColdFire Family Programmer's
//! Reference Manual, rev. 3, and m68k-elf-as 2.47.
#![cfg(feature = "m68k")]

mod common;
use common::*;
use rsasm::{
    arch::{self, CpuOption},
    lexer::Dialect,
};

#[test]
fn coldfire_parts_and_option_flags() {
    for (name, flags) in [
        ("cfv2", 1),
        ("cfv3", 0x23),
        ("cfv4", 0x15),
        ("cfv4e", 0x8065),
        ("mcf5208", 0x23),
        ("mcf5475", 0x8065),
        ("cfv4,emac-b", 0x25),
        ("mcf54451,no-emac-b", 0x26),
    ] {
        let a = arch::lookup(name).unwrap();
        assert_eq!(a.elf_flags(&a.initial_state()), flags, "{name}");
        let m = arch::lookup("m68k").unwrap();
        let mut state = m.initial_state();
        m.select_option(&mut state, CpuOption::Cpu, name).unwrap();
        assert_eq!(m.elf_flags(&state), flags, "{name}");
    }
}

#[test]
fn dual_accumulators_select_both_signs_and_both_destinations() {
    // CFPRM ch. 6. The first accumulator straddles the two words. The
    // primary and secondary signs are bits 8 and 1 of the extension.
    let src = " maaac.l d1,d2,acc1,acc3\n masac.w a0.u,d3.l,<<,acc2,acc0\n \
               msaac.w d5.l,a4.u,>>,acc3,acc1\n mssac.l a6,a7,acc0,acc2";
    for cpu in ["mcf54451", "cfv3,emac-b", "isac,emacb"] {
        assert_eq!(
            hex(&text_dialect(cpu, Dialect::Motorola, src)),
            "a4 81 08 0d a6 08 02 53 a8 c5 07 95 ae 4e 09 0b"
        );
    }
    assert_eq!(
        hex(&text_dialect(
            "mcf54455",
            Dialect::Gas,
            "masacw %a0u,%d3l,#1,%acc2,%acc0\nmssacl %a6,%a7,%acc0,%acc2"
        )),
        "a6 08 02 53 ae 4e 09 0b"
    );
    for cpu in [
        "68040",
        "cfv2",
        "cfv4",
        "cfv3",
        "54455,no-emac-b",
        "54455,no-mac",
    ] {
        errors_dialect(cpu, Dialect::Motorola, " maaac.l d1,d2,acc1,acc3");
    }
    for tail in [
        "acc1",
        "#1,acc2",
        "acc1,mask",
        "macsr,acc1",
        "acc0,acc4",
        "(a4),d2,acc0,acc3",
    ] {
        errors_dialect(
            "54455",
            Dialect::Motorola,
            &format!(" msaac.l d0,d1,{tail}"),
        );
    }
}

#[test]
fn mac_and_emac_registers_scales_and_parallel_loads() {
    for (cpu, src, expected) in [
        ("mcf5206e", "mac.l d1,d2", "a4 01 08 00"),
        ("cfv3", "mac.w d1l,d2u", "a4 01 00 80"),
        ("cfv3", "msac.w a1u,d2l", "a4 09 01 40"),
        ("cfv3", "mac.l d1,a2,(a4)&,d5", "aa 94 a8 21"),
        ("cfv3", "mac.l d1,d2,#-1", "a4 01 0e 00"),
        ("cfv4", "mac.l d0,d1,<<", "a2 00 0a 00"),
        ("cfv4e", "mac.l d0,d1,>>,acc3", "a2 80 0e 10"),
        ("cfv4e", "mac.w d1u,a2l,(a4),d5,acc3", "aa 14 a0 51"),
        ("cfv4e", "mac.l d1,d2,4(a0),a3,acc2", "a6 e8 28 11 00 04"),
        ("cfv4e", "msac.l d1,a2,-(a4),d5,acc0", "aa a4 a9 01"),
        ("cfv4", "move.l d2,acc", "a1 02"),
        ("cfv3", "move.l macsr,ccr", "a9 c0"),
        ("cfv4e", "move.l acc3,acc2", "a5 13"),
        ("cfv4e", "move.l accext01,d2", "ab 82"),
        ("cfv4e", "move.l #1,mask", "ad 3c 00 00 00 01"),
        ("cfv4e", "movclr.l acc2,d2", "a5 c2"),
    ] {
        assert_eq!(
            hex(&text_dialect(cpu, Dialect::Motorola, &format!(" {src}\n"))),
            expected,
            "{cpu} {src}"
        );
    }
    assert_eq!(
        hex(&text_dialect(
            "mcf5475",
            Dialect::Gas,
            "macw %d1u,%a2l,(%a4),%d5,%acc3\nmovclrl %acc1,%a0"
        )),
        "aa 14 a0 51 a3 c8"
    );
}

#[test]
fn mac_rejects_invalid_parts_registers_and_addressing_modes() {
    for (cpu, src) in [
        ("cfv2", "mac.l d1,d2"),
        ("cfv4", "mac.l d1,d2,acc2"),
        ("mcf5307", "movclr.l acc,d1"),
        ("mcf5307", "move.l acc1,d0"),
        ("cfv4e", "move.l acc1,(a0)"),
        ("cfv4e", "mac.w d0,d1"),
        ("cfv4e", "mac.l d0,d1,(a0,d1),a7"),
        ("cfv4e", "mac.l d0,d1,#4,acc2"),
        ("cfv4e", "mac.l d0,d1,acc4"),
    ] {
        errors_dialect(cpu, Dialect::Motorola, &format!(" {src}\n"));
    }
}

#[test]
fn cpu32_table_lookup_forms() {
    let src = " tblu.b d0:d1,d2\n tbls.l d3:d5,d7\n tblun.w d1:d4,d5\n tblsn.b d0:d5,d3\n tblu.b (a0),d1\n tblsn.l 4(a0),d4";
    assert_eq!(
        hex(&text_dialect("cpu32", Dialect::Motorola, src)),
        "f8 00 20 01 f8 03 78 85 f8 01 54 44 f8 00 3c 05 f8 10 11 00 f8 28 4d 80 00 04"
    );
    errors_dialect("cpu32", Dialect::Motorola, " tbls.w (a0)+,d4");
    errors_dialect("68040", Dialect::Motorola, " tblu.w d0:d1,d2");
}

#[test]
fn model_numbers_select_coldfire_cores_and_control_registers() {
    for model in include_str!("../tools/vasm-check/coldfire.txt").split_whitespace() {
        let name = format!("mcf{model}");
        let plain = arch::lookup(model).unwrap();
        let a = arch::lookup(&name).unwrap();
        assert_eq!(plain.name(), a.name(), "{model}");
        assert_eq!(
            hex(&text_dialect(&name, Dialect::Motorola, " moveq #2,d0\n")),
            "70 02"
        );
    }
    for model in ["52231", "mcf52232", "5223x", "5301x"] {
        assert_eq!(
            hex(&text_dialect(
                model,
                Dialect::Motorola,
                " movclr.l acc2,d2\n"
            )),
            "a5 c2"
        );
    }
    errors_dialect("520x", Dialect::Motorola, " movclr.l acc2,d2\n");
    assert!(arch::lookup("mcf52553").is_none());
}
