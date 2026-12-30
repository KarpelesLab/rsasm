//! Instruction field and address calculations for the flat-image targets.
#![cfg(feature = "retro")]

mod common;
use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::section::SectionId;

fn assemble(cpu: &str, src: &str) -> Assembler {
    let a = arch::lookup(cpu).unwrap();
    let opts = Options::new()
        .with_dialect(a.default_dialect())
        .with_relocatable(false);
    let mut asm = Assembler::new(a, opts);
    asm.assemble_str("test.s", src);
    asm.finish();
    asm
}

#[track_caller]
fn check(cpu: &str, src: &str, bytes: &str) {
    let asm = assemble(cpu, src);
    assert!(
        !asm.diags.has_errors(),
        "{src}\n{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        common::hex(&asm.section_bytes(SectionId(0))),
        bytes,
        "{src}"
    );
}

#[track_caller]
fn reject(cpu: &str, cases: &[&str]) {
    for src in cases {
        assert!(
            assemble(cpu, src).diags.has_errors(),
            "{cpu} accepted {src}"
        );
    }
}

#[test]
fn sweet16_register_nibbles_and_relative_control_flow() {
    check(
        "sweet16",
        "SET R1,$1234\nLD 2\nST R3\nLD @4\nST @R5\nLDD @6\nSTD @7\nPOP @8\nSTP @9\nADD 10\nSUB R11\nPOPD @R12\nCPR R13\nINR 14\nDCR r15\n",
        "11 34 12 22 33 44 55 66 77 88 99 aa bb cc dd ee ff",
    );
    check(
        "sweet16",
        "start: br end\nbnc start\nbc start\nbp start\nbm start\nbz start\nbnz start\nbm1 start\nbnm1 start\nbk\nrs\nbs start\nend: rtn\n",
        "01 14 02 fc 03 fa 04 f8 05 f6 06 f4 07 f2 08 f0 09 ee 0a 0b 0c ea 00",
    );
    reject(
        "sweet16",
        &[
            "set 1",
            "ld r16",
            "pop 1",
            "ldd 2",
            "add @4",
            "bs 130",
            "set 3,65536",
        ],
    );
}
