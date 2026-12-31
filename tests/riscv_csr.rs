//! RISC-V controls, aliases and optional diagnostics, checked with GNU as 2.47.
#![cfg(feature = "riscv")]

mod common;
use common::*;
use rsasm::arch::{TargetFlag, lookup};
use rsasm::assembler::{Assembler, Options};

#[test]
fn named_csrs_and_aliases_have_their_architectural_numbers() {
    for (name, number) in [
        ("hpmcounter31", 0xc1f),
        ("mhpmcounter31h", 0xb9f),
        ("mhpmevent31", 0x33f),
        ("pmpaddr63", 0x3ef),
        ("pmpcfg15", 0x3af),
        ("vsstatus", 0x200),
        ("hgatp", 0x680),
        ("vlenb", 0xc22),
        ("th.vstart", 0x008),
        ("dscratch", 0x7b2),
        ("mcontrol6", 0x7a1),
        ("tdata1", 0x7a1),
        ("mconfigptr", 0xf15),
        ("stimecmp", 0x14d),
    ] {
        let src = format!("csrr a0,{name}");
        let asm = assemble_for("riscv64", &src);
        assert_eq!(asm.diags.render(&asm.sm, false), "", "{name}");
        assert_eq!(
            text_for("riscv64", &src),
            text_for("riscv64", &format!("csrr a0,{number}"))
        );
    }
    errors_for("riscv64", "csrr a0,hpmcounter32");
    errors_for("riscv64", "csrr a0,pmpaddr64");
}

#[test]
fn floating_point_control_pseudos() {
    let src = "frcsr a0
        frflags a1
        frrm a2
        fsrm a0
        fsrm a1,a0
        fscsr a0
        fsflags a2
        fsrmi 7
        fsflagsi a3,31";
    let expected = "73 25 30 00 f3 25 10 00 73 26 20 00 73 10 25 00 f3 15 25 00 73 10 35 00 73 10 16 00 73 d0 23 00 f3 d6 1f 00";
    for isa in ["rv64if", "rv64i_zfinx"] {
        assert_eq!(
            hex(&text_for("riscv64", &format!(".option arch, {isa}\n{src}"))),
            expected
        );
    }
    for insn in [
        "fsrmi 32",
        "fsflagsi -1",
        "fsrm 3",
        "fscsr fa0",
        "frflags",
        "fsflags a0,a1,a2",
    ] {
        errors_for("riscv64", insn);
    }
    errors_for("riscv64", ".option arch,rv64i_zicsr\nfrcsr a0");
}

fn checks(enabled: bool, src: &str) -> String {
    let opts = Options::new().with_target_flag(TargetFlag::CsrCheck(enabled));
    let mut asm = Assembler::new(lookup("riscv64").unwrap(), opts);
    asm.assemble_str("csr.s", src);
    asm.finish();
    let report = asm.diags.render(&asm.sm, false);
    assert!(!asm.diags.has_errors(), "{report}");
    report
}

#[test]
fn read_only_checks_distinguish_zero_sources_from_unconditional_writes() {
    let reads = "csrr a0,cycle
        csrrs a0,cycle,zero
        csrrc zero,cycle,zero
        csrsi 0xc00,0
        csrci time,0
        unimp";
    assert!(checks(true, reads).is_empty());
    let writes = "csrrw a0,cycle,zero
        csrrwi a0,time,0
        csrs 0xc00,a1
        csrci instret,1";
    assert!(checks(false, writes).is_empty());
    assert_eq!(checks(true, writes).matches("read-only CSR").count(), 4);
}

#[test]
fn scoped_csr_diagnostics_track_the_local_isa() {
    let src = ".option csr-check
        .option arch, rv64i_zicsr
        csrr a0,cycleh
        csrr a0,fflags
        .option push
        .option no-csr-check
        csrr a0,fflags
        .option pop
        .option arch,+f
        csrr a0,fflags
        csrr a0,vl
        .option arch,+v
        csrr a0,vl
        .option no-csr-check
        csrw cycle,a0";
    let report = checks(false, src);
    assert_eq!(report.matches("warning:").count(), 3, "{report}");
    assert!(report.contains("requires RV32"));
    assert!(report.contains("extension `f`"));
    assert!(report.contains("extension `zve32x`"));
    let src = ".option arch,rv64i_smaia\ncsrr a0,miselect";
    assert!(checks(true, src).is_empty());
    errors_for("riscv64", ".option csr-check, junk");
}

#[test]
fn privileged_specification_attributes_apply_before_instructions() {
    let report = checks(true, "csrr a0,pmpaddr63\ncsrr a0,ustatus");
    assert!(report.contains("CSR `pmpaddr63` is unavailable in privileged specification 1.11"));
    let report = checks(
        true,
        ".attribute priv_spec,1\n.attribute priv_spec_minor,13\ncsrr a0,pmpaddr63\ncsrr a0,ustatus",
    );
    assert!(report.contains("CSR `ustatus` is unavailable in privileged specification 1.13"));
    assert_eq!(report.matches("warning:").count(), 1);
    for src in [
        "nop\n.attribute priv_spec,1",
        ".attribute priv_spec,1\nnop",
        ".attribute priv_spec,1\n.attribute priv_spec_minor,14\nnop",
        ".attribute 8,1\n.attribute 10,12\n.attribute 12,1\nnop",
    ] {
        errors_for("riscv64", src);
    }
}
