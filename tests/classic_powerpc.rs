//! Golden instructions from GNU powerpc64-linux-gnu-as 2.47. For each
//! group use -m<model> and -a32 (-a64 for the 620). The 460 uses -m440.
#![cfg(feature = "powerpc")]
mod common;
use common::*;

#[test]
fn classic_and_embedded_models() {
    for (model, src, expected) in [
        (
            "power",
            "a 3,4,5\ndoz 4,5,6\ncal 3,16(4)\nbr",
            "7c 64 28 14 7c 85 32 10 38 64 00 10 4e 80 00 20",
        ),
        (
            "power2",
            "dozi 4,5,1\nlfq 2,16(3)\nstfq 4,8(5)",
            "24 85 00 01 e0 43 00 10 f0 85 00 08",
        ),
        (
            "ppc403",
            "mfdcr 3,66\nwrteei 1\nrfci\nmfpid 3",
            "7c 62 12 86 7c 00 81 46 4c 00 00 66 7c 71 ea a6",
        ),
        (
            "ppc405",
            "mulhhw 3,4,5\nmfsprg 3,4\nmfpid 3\nmtpid 4",
            "10 64 28 50 7c 64 42 a6 7c 71 ea a6 7c 91 eb a6",
        ),
        (
            "ppc440",
            "wrteei 1\ntlbre 3,4,1\ntlbwe 3,4,1\nrfci\nmfpid 3",
            "7c 00 81 46 7c 64 0f 64 7c 64 0f a4 4c 00 00 66 7c 70 0a a6",
        ),
        (
            "ppc460",
            "isel 3,4,5,6\nwrtee 3\ntlbsync",
            "7c 64 29 9e 7c 60 01 06 7c 00 04 6c",
        ),
        (
            "ppc601",
            "doz 3,4,5\nabs 3,4\nadd 3,4,5",
            "7c 64 2a 10 7c 64 02 d0 7c 64 2a 14",
        ),
        (
            "ppc603",
            "addi 3,4,-5\nlwz 6,12(4)\nblr\nclrlslwi 3,4,5,2\nstfiwx 3,4,5",
            "38 64 ff fb 80 c4 00 0c 4e 80 00 20 54 83 10 fa 7c 64 2f ae",
        ),
        (
            "ppc604",
            "addo. 3,4,5\nlhz 7,8(6)\nstb 7,4(6)\nmfibatu 3,1",
            "7c 64 2e 15 a0 e6 00 08 98 e6 00 04 7c 72 82 a6",
        ),
        (
            "ppc620",
            "ld 3,8(4)\nstd 3,16(4)\nsld 3,4,5\nclrlsldi 3,4,7,2",
            "e8 64 00 08 f8 64 00 10 7c 83 28 36 78 83 11 48",
        ),
        (
            "ppc750",
            "stw 3,8(4)\nlwzx 5,6,7\nmfcr 3",
            "90 64 00 08 7c a6 38 2e 7c 60 00 26",
        ),
        (
            "ppc750cl",
            "ps_add 3,4,5\npsq_l 3,-16(7),1,5",
            "10 64 28 2a e0 67 df f0",
        ),
        (
            "ppc7400",
            "vaddubm 1,2,3\nvor 1,2,3",
            "10 22 18 00 10 22 1c 84",
        ),
        (
            "ppc7450",
            "vperm 1,2,3,4\nvxor 4,5,6",
            "10 22 19 2b 10 85 34 c4",
        ),
        (
            "ppc860",
            "mfspr 3,26\nmfmd_ctr 4\nmfmi_ctr 4",
            "7c 7a 02 a6 7c 98 c2 a6 7c 90 c2 a6",
        ),
        (
            "booke",
            "wrteei 0\ntlbsync\nrfci\ntlbre\ntlbwe\nmftb 3",
            "7c 00 01 46 7c 00 04 6c 4c 00 00 66 7c 00 07 64 7c 00 07 a4 7c 6c 42 a6",
        ),
        (
            "e300",
            "mfpmr 3,16\nmtpmr 16,3\nicbt 0,3,4",
            "7c 70 02 9c 7c 70 03 9c 7c 03 20 2c",
        ),
        (
            "e500",
            "evaddw 3,4,5\nevldd 6,24(7)\nevstdd 6,32(7)\nevfsadd 1,2,3\nefsmul 4,5,6\nmfpmr 3,16",
            "10 64 2a 00 10 c7 1b 01 10 c7 23 21 10 22 1a 80 10 85 32 c8 7c 70 02 9c",
        ),
        (
            "e500",
            "evsplati 3,-5\nevcmpgts cr4,3,4\nevsel 3,4,5,cr1\nevmr 3,6\neieio\nlwsync",
            "10 7b 02 29 12 03 22 31 10 64 2a 79 10 66 32 17 7c 20 06 ac 7c 00 04 ac",
        ),
        (
            "e500mc",
            "mbar 3\nrfci\nwrteei 0\ntlbivax 3,4",
            "7c 60 06 ac 4c 00 00 66 7c 00 01 46 7c 03 26 24",
        ),
    ] {
        assert_eq!(hex(&text_for(model, src)), expected, "{model}: {src}");
    }
}

#[test]
fn shared_select_encodings_keep_the_embedded_isel_note() {
    for src in [
        "isel 3,4,5,6",
        "isellt 3,4,5",
        "iselgt 3,4,5",
        "iseleq 3,4,5",
    ] {
        let bytes = text_for("powerpc", src);
        for cpu in ["e500", "e500mc", "ppcvle", "ppc440", "powerpc"] {
            let asm = assemble_for(cpu, src);
            assert!(!asm.diags.has_errors(), "{cpu}: {src}");
            assert_eq!(section(&asm, ".text"), bytes, "{cpu}: {src}");
            let note = asm
                .sections
                .iter()
                .find(|s| asm.interner.get(s.name) == ".PPC.EMB.apuinfo")
                .map(|s| hex(&asm.section_bytes(s.id)));
            if matches!(cpu, "e500" | "e500mc" | "ppcvle") {
                // NXP VLEPIM §2.1, ISEL unit 0x40, revision 1.
                assert_eq!(
                    note.as_deref(),
                    Some("00 00 00 08 00 00 00 04 00 00 00 02 41 50 55 69 6e 66 6f 00 00 40 00 01"),
                    "{cpu}: {src}"
                );
            } else {
                assert!(note.is_none(), "{cpu}: {src}");
            }
        }
    }
}

#[test]
fn selection_and_cpu_specific_encodings() {
    let src =
        ".machine 405\nmfpid 3\n.cpu e500\nmfpid 3\n.machine \"603\"\neieio\n.arch e500\neieio";
    assert_eq!(
        hex(&text_for("powerpc", src)),
        "7c 71 ea a6 7c 70 0a a6 7c 00 06 ac 7c 20 06 ac"
    );
    for (cpu, src) in [
        ("ppc403", "mulhhw 3,4,5"),
        ("ppc603", "wrteei 1"),
        ("ppc750", "ps_add 3,4,5"),
        ("ppc750", "vaddubm 1,2,3"),
        ("ppc601", "evaddw 3,4,5"),
        ("booke", "evaddw 3,4,5"),
        ("e500mc", "evaddw 3,4,5"),
        ("ppc405", "isel 3,4,5,6"),
        ("e500", "stfiwx 3,4,5"),
        ("ppc7400", "xxlor 32,33,34"),
        ("power", "add 3,4,5"),
        ("e500", "mfdcr 3,66"),
    ] {
        errors_for(cpu, src);
    }
}

#[test]
fn check_special_fields() {
    for src in [
        "evldd 3,4(5)",
        "evstdd 3,256(5)",
        "evlhhesplat 3,-2(5)",
        "evsplati 4,-17",
        "evsel 3,4,5,8",
        "wrteei 2",
        "mfpmr 3,1024",
        "mfsprg 3,8",
        "mftb 3,2",
    ] {
        errors_for("e500", src);
    }
    for src in [
        "mfsprg 3,4",
        "mfibatu 3,4",
        "lswi 31,1,9",
        "lswx 4,5,4",
        "mtocrf 7,3",
        "clrlslwi 3,4,33,1",
    ] {
        errors_for("ppc603", src);
    }
}

#[test]
fn machine_push_pop_saves_the_selected_processor() {
    let src = r#"
        .machine push
        .machine 405
        mfpid 3
        .machine "PUSH"
        .cpu e500
        mfpid 3
        .machine pop
        mfpid 3
        .machine "pop"
        vaddubm 1,2,3
    "#;
    assert_eq!(
        hex(&text_for("powerpc", src)),
        "7c 71 ea a6 7c 70 0a a6 7c 71 ea a6 10 22 18 00"
    );
    errors_for(
        "ppc603",
        ".machine push\n.machine e500\n.machine pop\nevaddw 3,4,5",
    );
    assert!(errors_for("powerpc", ".machine pop").contains("without a matching push"));
    let limit = ".machine push\n".repeat(100);
    assert_eq!(
        hex(&text_for("powerpc", &format!("{limit}nop"))),
        "60 00 00 00"
    );
    assert!(errors_for("powerpc", &format!("{limit}.machine push")).contains("overflow"));
    errors_for("powerpc", ".machine push extra");
}

#[test]
fn static_branch_prediction_follows_processor_and_direction() {
    let src = "top: nop\nbeq+ fwd\nbeq- top\nfwd: blr\nbne+ top\nbne- fwd";
    for target in ["ppc603", "ppc750", "ppc440", "e500", "booke"] {
        assert_eq!(
            hex(&text_for(target, src)),
            "60 00 00 00 41 a2 00 08 41 a2 ff f8 4e 80 00 20 40 82 ff f0 40 a2 ff f8"
        );
    }
    // llvm-mc and GNU as -mpower10 use the AT field on recent processors.
    assert_eq!(
        hex(&text_for("powerpc64", src)),
        "60 00 00 00 41 e2 00 08 41 c2 ff f8 4e 80 00 20 40 e2 ff f0 40 c2 ff f8"
    );
    for (arch, insn, bytes) in [
        ("ppc603", "bdnz+ -4", "42 00 ff fc"),
        ("ppc603", "bdnzt+ 2,8", "41 22 00 08"),
        ("ppc603", "beqa+ -4", "41 82 ff fe"),
        ("ppc603", "beq +4", "41 82 00 04"),
        ("ppc603", "beqlr+ 1,1", "4d a6 08 20"),
        ("ppc603", "beqctr+ cr2,1", "4d aa 0c 20"),
        ("ppc603", "bdnzlr- 1", "4e 00 08 20"),
        ("ppc603", "blr 1", "4e 80 08 20"),
        ("e500mc", "beq+ .-8", "41 e2 ff f8"),
        ("powerpc", "bc+ 12,2,8", "41 e2 00 08"),
        ("powerpc", "bc- 4,2,-8", "40 c2 ff f8"),
        ("powerpc64le", "bdnz+ -8", "f8 ff 20 43"),
        ("powerpc64", "beqlr-", "4d c2 00 20"),
    ] {
        assert_eq!(hex(&text_for(arch, insn)), bytes, "{arch} {insn}");
    }
    for (arch, insn) in [
        ("power", "beq+ ."),
        ("e500mc", "bc 13,1,8"),
        ("ppc603", "b+ 0"),
        ("ppc603", "blr-"),
        ("ppc603", "bc+ 20,2,8"),
        ("ppc603", "bcctr 0,1"),
        ("ppc603", "bc 7,1,0"),
        ("powerpc64", "bc- 15,2,8"),
        ("powerpc64", "bdnzt+ 2,8"),
        ("powerpc64", "beqctr+ cr2,4"),
    ] {
        errors_for(arch, insn);
    }
}

#[test]
fn prediction_relocations_keep_the_instruction_bits() {
    let src = "beq+ ext\nbne- ext\nbeqa+ ext";
    let asm = assemble_for("ppc603", src);
    assert_eq!(
        hex(&text_for("ppc603", src)),
        "41 a2 00 00 40 82 00 00 41 a2 00 02"
    );
    assert_eq!(
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.kind))
            .collect::<Vec<_>>(),
        [(0, 11), (4, 11), (8, 7)]
    );
}

#[test]
fn ordinary_numbers_and_expressions_share_the_operand_grammar() {
    // Bare register numbers can bypass the expression arena. A following
    // operator, modifier or memory base still belongs to the same operand.
    let exprs = ".set n,3\nadd n,2+2,10/2\nlwz 4,2*4(3+2)\nli 5,0x1234ffff@l\n";
    let plain = "add 3,4,5\nlwz 4,8(5)\nli 5,-1\n";
    assert_eq!(text_for("ppc603", exprs), text_for("ppc603", plain));
    for src in [
        "add 3,,5",
        "add 3,4,",
        "add ,4,5",
        "lwz 3,4(5,6)",
        "add 3,4 5",
    ] {
        errors_for("ppc603", &format!("{src}\n"));
    }
}
