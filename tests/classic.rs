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

#[test]
fn pdp11_mode_fields_extensions_and_eis_fis() {
    check(
        "pdp11",
        "mov #0x1234,r0\nmov @#0x1234,r0\nmov (r1)+,-(sp)\nmov @(r1)+,@-(sp)\nmov 4(r3),@6(r4)\n",
        "c0 15 34 12 c0 17 34 12 66 14 6e 16 fc 1c 04 00 06 00",
    );
    check(
        "pdp11",
        "start: mov end,start\nbeq end\nsob r3,start\nend: rts pc\n",
        "f7 1d 06 00 fa ff 01 03 c5 7e 87 00",
    );
    check(
        "pdp11",
        "mul r0,r1\ndiv r1,r2\nash #3,r1\nashc r0,r4\nxor r2,r3\nfadd r2\nfsub r2\nfmul r2\nfdiv r2\n",
        "40 70 81 72 57 74 03 00 00 77 83 78 02 7a 0a 7a 12 7a 1a 7a",
    );
    reject(
        "pdp11",
        &[
            "div r1,r3",
            "ashc r1,r5",
            "jmp r0",
            "sob r2,4",
            "br 258",
            "beq 3",
            "trap 256",
            "fadd r8",
            "jsr r1,r0",
        ],
    );
}

#[test]
fn pdp11_fp11_modes_accumulators_and_memory() {
    check(
        "pdp11",
        "cfcc\nsetf\nseti\nsetd\nsetl\nldfps #7\nstfps (sp)\nstst r5\n",
        "00 f0 01 f0 02 f0 09 f0 0a f0 57 f0 07 00 8e f0 c5 f0",
    );
    check(
        "pdp11",
        "CLRF AC5\ntstd (r1)+\nABSF @-(SP)\nnegd @4(r3)\n",
        "05 f1 51 f1 ae f1 fb f1 04 00",
    );
    // MODD accepts odd AC numbers. They discard the integer part.
    check(
        "pdp11",
        "mulf ac4,ac3\nMODD AC5,AC1\naddf @r3,ac1\nldd -(sp),ac0\nsubf @(r2)+,ac2\ncmpd ac0,ac3\nstf ac3,ac5\ndivd @#0x1234,ac1\n",
        "c4 f2 45 f3 4b f4 26 f5 9a f6 c0 f7 c5 f8 5f f9 34 12",
    );
    check(
        "pdp11",
        "stexp ac2,r4\nstcfi ac1,r3\nstcdf ac3,ac4\nldexp #-4,ac1\nldcld r2,ac0\nldcfd ac5,ac2\n",
        "84 fa 43 fb c4 fc 57 fd fc ff 02 fe 85 ff",
    );
    check(
        "pdp11",
        "a: ldf b,ac2\nstd ac3,@a\nb: rts pc\n",
        "b7 f5 04 00 ff f8 f8 ff 87 00",
    );
    reject(
        "pdp11",
        &[
            "ldf r3,ac1",
            "clrd ac6",
            "addf ac0,ac4",
            "stf ac4,(r0)",
            "ldexp ac3,ac0",
            "stcfi ac0,ac1",
            "stst ac0",
            "stf ac0,#2.0",
            "clrf #123",
            "setd ac0",
            "ldd ac2",
            "tstd ac1,ac2",
        ],
    );
}

#[test]
fn pdp11_fp11_immediate_is_one_word_even_in_double_and_long_modes() {
    // PDP-11/45 Handbook §7.7. The following word is an instruction.
    check(
        "pdp11",
        "setd\nldd #-1.5,ac3\nsetl\nldcld #0x1234,ac2\nrts pc\n",
        "09 f0 d7 f5 c0 c0 0a f0 97 fe 34 12 87 00",
    );
    check(
        "pdp11",
        "ldf #1.5,ac0\nldf #^F1,ac2\nldf #^f-2.5,ac1\nldf #-0.0,ac0\nldf #0x4000,ac0\n",
        "17 f5 c0 40 97 f5 80 40 57 f5 20 c1 17 f5 00 00 17 f5 00 40",
    );
    // Halfway, carry into the exponent, and the endpoints of the exponent range.
    check(
        "pdp11",
        "ldf #1.00390625,ac2\nldf #1.99609375,ac2\nldf #2.938735877055719e-39,ac3\nldf #1.6947656946257664e38,ac3\n",
        "97 f5 81 40 97 f5 00 41 d7 f5 80 00 d7 f5 ff 7f",
    );
    reject(
        "pdp11",
        &[
            "ldf #,ac2",
            "ldf #1.0e-41,ac0",
            "ldf #1.0e-400,ac0",
            "ldd #1.7e38,ac0",
            "ldf #1.0e400,ac0",
            "ldcld #65536,ac0",
            "ldcif #1.5,ac1",
        ],
    );
}

#[test]
fn spc700_memory_order_bit_fields_and_direct_pages() {
    check(
        "spc700",
        r#"  mov a,#0x42
  mov 0x11,0x22
  mov a,[0x12+x]
  mov a,[0x12]+y
  mov (x)+,a
  or1 c,/0x1234.3
  set1 0x12.7
  bbs 0x12.4,done
  mov1 0x1234.7,c
  tcall 7
  pcall 4
done:
  stop
"#,
        "e8 42 fa 22 11 e7 12 f7 12 af 2a 34 72 e2 12 83 12 06 ca 34 f2 71 4f 04 ff",
    );
    check(
        "spc700",
        " .equ n,2\n set1 0x12.n\n or1 c,0x1234.n\n not1 0x1111.n+1\n",
        "42 12 0a 34 52 ea 11 71",
    );
    check(
        "spc700",
        "mov a,here\nmov a,!$10\nmov $11,#$ff\nhere: mov x,$10+y\nmov a,$1234+x\n.p1\nmov $112,a\nmov a,$80\np0\nmov a,$00\n",
        "e4 08 e5 10 00 8f ff 11 f9 10 f5 34 12 c4 12 e5 80 00 e4 00",
    );
    reject(
        "spc700",
        &[
            "mov a,#256",
            "mov x,(x)",
            "set1 1.8",
            "or1 c,$20",
            "mov a,#$20.1",
            "not1 $20.1.2",
            "mov1 c,$2000.1",
            "tcall 16",
            "bbc $33.7,131",
            "mov a,[256+x]",
            "movw ya,!$10",
        ],
    );
}

// One instruction per opcode in numerical order. A branch names the
// following label so each example can also be assembled in isolation.
#[test]
fn spc700_all_256_opcode_slots() {
    let mut count = 0;
    let mut lines = include_str!("../tools/vasm-check/cases/spc700.s")
        .lines()
        .peekable();
    while let Some(line) = lines.next() {
        let label = lines.next_if(|s| s.ends_with(':')).unwrap_or("");
        let asm = assemble("spc700", &format!("{line}\n{label}\n"));
        assert!(
            !asm.diags.has_errors(),
            "{line}: {}",
            asm.diags.render(&asm.sm, false)
        );
        let bytes = asm.section_bytes(SectionId(0));
        assert_eq!(bytes[0] as usize, count, "{line}");
        count += 1;
    }
    assert_eq!(count, 256);
}

#[test]
fn unsp_word_addresses_and_isa_10_11() {
    for cpu in ["unsp", "unsp1.1"] {
        check(
            cpu,
            "ld r1,#0x1234\nld r1,[bp+3]\nld r1,[r3++]\nst r1,ds:[++r3]\nadd r1,r2 lsl 2\npush r1-r4,[sp]\npop r1,r4,(sp)\n",
            "09 93 34 12 03 92 d3 92 fb d2 4a 03 a0 d8 a0 90",
        );
        check(
            cpu,
            "start: jne done\ncall 0x321234\ngoto 0x123456\ndone: jmp start\nbreak\nretf\nreti\n",
            "04 4e 72 f0 34 12 92 fe 56 34 46 ee 60 f1 90 9a 98 9a",
        );
        check(
            cpu,
            "call here\ngoto here+1\nhere: nop\n",
            "40 f0 04 00 80 fe 05 00 65 f1",
        );
        check(
            cpu,
            "ljne 0x1234\nljmp 0x1234\n",
            "02 5e 80 fe 34 12 80 fe 34 12",
        );
        reject(
            cpu,
            &[
                "push r4,r1,[sp]",
                "ld r1,[bp+64]",
                "jmp 65",
                "st r1,#4",
                "add r1,r2 asr 5",
                "call 0x400000",
                "mul.uu r1,r2",
                "mac r1,r2,17",
                "ld r1,#65536",
            ],
        );
    }
}

#[test]
fn addresses_are_measured_in_cpu_units() {
    check("unsp", "jmp dest+1\ndest: nop\nretf\n", "01 ee 65 f1 90 9a");
    check("unsp", "here: jmp here\n", "41 ee");
    check("pdp11", "mov 0xff00,r0\n", "c0 1d fc fe");
    check(
        "tr3200",
        "mov %flags,%ia\njmp %bp,0x40\ncall 0x1234\n",
        "0e 00 3c 40 10 00 b0 4b 8d 04 80 26",
    );
    check(
        "jaguar-gpu",
        "jump cc_nz,(r7)\njump cs_z,(r8)\njump nn_nz,(r9)\n",
        "d0 e5 d1 0a d1 35",
    );
}

#[test]
fn flat_only_targets_cannot_emit_an_elf_with_no_machine() {
    for cpu in ["jaguar-gpu", "jaguar-dsp", "tr3200", "unsp", "unsp11"] {
        let mut asm = Assembler::new(arch::lookup(cpu).unwrap(), Options::new());
        asm.assemble_str("test.s", ".long 0\n");
        asm.finish();
        assert!(!asm.diags.has_errors());
        let err = rsasm::output::elf::build(&asm).unwrap_err();
        assert!(err.to_string().contains("-f bin"), "{cpu}: {err}");
    }
}

#[test]
fn aligned_instruction_labels_follow_embedded_bytes() {
    check("pdp11", ".byte 1\nentry: br entry\n", "01 a0 ff 01");
    check("jaguar-dsp", ".byte 1\nentry: jr entry\n", "01 e4 d7 e0");
    check(
        "tr3200",
        ".byte 1\nentry: rjmp entry\n",
        "01 00 00 00 ff ff bf 27",
    );
    check("sweet16", "db 1\nentry: br entry\n", "01 01 fe");
}
