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

#[test]
fn tr3200_registers_literals_stores_and_pc() {
    check(
        "tr3200",
        "sleep\nret\nrfi\nadd %r7,%r6,%r5\nmov %r10,%sp\nstore %r1,1024,%r7\nstoreb 0xff0b0000,%r10\n",
        "00 00 00 00 00 00 00 01 00 00 00 02 05 80 1d 84 0d 00 28 40 00 44 9c 96 00 00 e8 4a 00 00 0b ff",
    );
    check(
        "tr3200",
        "a: xor %r1,%r2,-8192\nand %r1,%r2,8192\nrjmp b\nrcall a\nb: call 0x400\n",
        "00 a0 84 82 00 80 c4 80 00 20 00 00 01 00 80 27 fb ff bf 28 00 01 80 26",
    );
    check("tr3200", "rjmp 0x1000000\n", "00 00 c0 27 f8 ff ff 00");
    reject(
        "tr3200",
        &[
            "mov %r16,1",
            "pop 2",
            "swp %r0,1",
            "jmp 3",
            "add %bp,%y,%r16",
            "add %r0,1,2",
            "mov %r1,0x100000000",
        ],
    );
}

#[test]
fn jaguar_shared_layout_and_variant_opcodes() {
    for cpu in ["jaguar-gpu", "jaguar-dsp"] {
        check(
            cpu,
            "a: movei #0x12345678,r1\nadd r1,r2\nshlq #1,r2\naddq #32,r2\nmove pc,r5\njr nz,a\njump eq,(r7)\nnop\n",
            "98 01 56 78 12 34 00 22 63 e2 08 02 cc 05 d7 01 d0 e2 e4 00",
        );
        check(
            cpu,
            "load (r14+1),r2\nstore r3,(r15+r4)\nloadw (r5),r6\ncmpq #-16,r31\n",
            "ac 22 f4 83 a0 a6 7e 1f",
        );
        reject(
            cpu,
            &[
                "add r1,r32",
                "moveq #32,r2",
                "jr 34",
                "jr 3",
                "cmpq #16,r4",
                "addq #0,r0",
                "load (r12+2),r3",
                "storeb r1,(r15+r2)",
            ],
        );
    }
    check(
        "jaguar-gpu",
        "loadp (r4),r3\nstorep r3,(r4)\npack r1\nunpack r2\nsat24 r3\n",
        "a8 83 c0 83 fc 01 fc 22 f8 03",
    );
    check(
        "jaguar-dsp",
        "addqmod #1,r2\nsubqmod #32,r4\nsat16s r3\nsat32s r2\nmirror r1\n",
        "fc 22 80 04 84 03 a8 02 c0 01",
    );
    reject("jaguar-dsp", &["pack r1", "storep r4,(r2)", "sat16 r2"]);
    reject("jaguar-gpu", &["mirror r1", "sat32s r3", "subqmod #1,r1"]);
}
