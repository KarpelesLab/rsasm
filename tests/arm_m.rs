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

#[test]
fn low_overhead_loops_and_tail_predication() {
    for (src, bytes) in [
        ("dls lr, lr", "4e f0 01 e0"),
        ("wls lr,r2,#2", "42 f0 01 c8"),
        ("wls lr,r2,#4094", "42 f0 ff cf"),
        ("le lr,#-1172", "0f f0 4b c2"),
        ("le #-12", "2f f0 07 c0"),
        ("le lr,.-4090", "0f f0 ff cf"),
        (
            "wls lr,r2,exit\nbody:nop\nle lr,body\nexit:nop",
            "42 f0 03 c8 00 bf 0f f0 03 c8 00 bf",
        ),
        (
            ".arch_extension mve\nwlstp.8 lr,r1,exit\ndlstp.16 lr,r2\ndlstp.32 lr,r3\ndlstp.64 lr,lr\nletp lr,.-4\nexit:lctp",
            "01 f0 09 c0 12 f0 01 e0 23 f0 01 e0 3e f0 01 e0 1f f0 05 c0 0f f0 01 e0",
        ),
        (".arch_extension mve\nit eq\nlctpeq", "08 bf 0f f0 01 e0"),
    ] {
        assert_eq!(
            hex(&text_for("thumb", &format!(".arch armv8.1-m.main\n{src}"))),
            bytes,
            "{src}"
        );
    }
    for src in [
        "dls r0,r2",
        "dls lr,sp",
        "dls lr,pc",
        "dls.n lr,r1",
        "wls lr,r1,0",
        "wls lr,r1,3",
        "wls lr,r1,4096",
        "wls lr,r1,.",
        "wls lr,r1,external",
        "le lr,0",
        "le .+6",
        "le lr,#-4096",
        "le lr,#-1",
        "le r0,.-2",
        "it eq\ndlseq lr,r2",
        "letp lr,.",
        "dlstp.8 lr,r5",
        "wlstp.32 lr,r0,8",
        ".arch_extension mve\nletp .",
        ".arch_extension mve\nwlstp lr,r1,2",
        ".arch_extension mve\ndlstp.128 lr,r1",
        ".arch_extension mve\ndlstp.8 r2,r1",
        ".arch_extension mve\ndlstp.16 lr,sp",
        ".arch_extension mve\nlctp r0",
    ] {
        errors_for("thumb", &format!(".arch armv8.1-m.main\n{src}"));
    }
    errors_for("thumb", ".arch armv8-m.main\ndls lr,r2");
    errors_for("arm", ".arch armv8.1-m.main\ndls lr,r2");
}

#[test]
fn armv81m_selection_and_future_branches() {
    for (src, bytes) in [
        ("csel r1,r2,zr,lt", "52 ea bf 81"),
        ("cinc r2,r3,ne", "53 ea 03 92"),
        ("cinv r4,zr,cs", "5f ea 3f a4"),
        ("cneg r4,lr,gt", "5e ea de b4"),
        ("cset r4,ne", "5f ea 0f 94"),
        ("csetm r4,eq", "5f ea 1f a4"),
        ("csinc r1,r2,zr,hi", "52 ea 8f 91"),
        ("csinv lr,zr,r2,cc", "5f ea 32 ae"),
        ("csneg r3,r4,r5,vs", "54 ea 65 b3"),
        ("bf 30,-65536", "d0 f7 01 e0"),
        ("bfl 30,262142", "bf f7 ff cf"),
        ("bfx 8,r5", "65 f2 01 e0"),
        ("bflx 10,lr", "fe f2 01 e0"),
        ("bfcsel 30,-4096,34,ne", "87 f7 01 e0"),
        (
            "bfcsel one,done,two,eq\nnop\none:nop\ntwo:nop\ndone:nop",
            "80 f0 03 e8 00 bf 00 bf 00 bf 00 bf",
        ),
        ("bfcsel .+6,.+18,.+10,gt", "b2 f0 07 e8"),
    ] {
        assert_eq!(
            hex(&text_for("thumb", &format!(".arch armv8.1-m.main\n{src}"))),
            bytes,
            "{src}"
        );
    }
    for src in [
        "csel sp,r1,r2,gt",
        "cset zr,eq",
        "csneg r2,pc,r1,lt",
        "cset r1,al",
        "cinv r2,r3,zz",
        "it ne\ncselne r0,r1,r2,ls",
        "bfx 2,sp",
        "bflx 8,pc",
        "bf 0,2",
        "bf 32,2",
        "bf 2,65536",
        "bf 2,external+1",
        "bfl 2,-262146",
        "bfcsel 2,4096,4,eq",
        "bfcsel 2,1,4,eq",
        "bfcsel 2,8,8,lt",
        "bfcsel .+6,8,4,ne",
        "bfcsel .+6,8,.+12,ne",
        "bfcsel 2,8,4,al",
    ] {
        errors_for("thumb", &format!(".arch armv8.1-m.main\n{src}"));
    }
    let src = ".arch armv8.1-m.main\nbf 2,target\nbfl 4,target\nbfcsel 2,target,4,eq";
    let asm = assemble_for("thumb", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let relocs: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
    assert_eq!(relocs, [(0, 136), (4, 138), (8, 137)]);
}

#[test]
fn cde_core_and_vector_fields() {
    for name in ["armv8-m.main", "armv8.1-m.main"] {
        let head = format!(".arch {name}\n.arch_extension cdecp0\n.arch_extension cdecp7\n");
        let src = format!(
            "{head}cx1 p0,r2,#8191\ncx1da p7,r10,r11,#44\ncx2d p7,r10,r11,r3,#322\n\
            cx3da p7,r10,r11,lr,r12,#63\ncx3 p0,r3,r4,apsr_nzcv,#54\nit eq\ncx1aeq p0,lr,#1"
        );
        assert_eq!(
            hex(&text_for("thumb", &src)),
            "3f ee bf 20 00 fe 6c a7 63 ee c2 a7 fe fe fa c7 e4 ee a3 f0 08 bf 00 fe 01 e0"
        );
        for fp in [
            ".arch_extension fp",
            ".fpu fpv5-sp-d16",
            ".fpu softvfp\n.arch_extension fp",
        ] {
            let src =
                format!("{head}{fp}\nvcx1 p0,s0,#6\nvcx1 p7,d15,#2047\nvcx3a p7,s31,s30,s25,#7");
            assert_eq!(
                hex(&text_for("thumb", &src)),
                "20 ec 06 00 2f ed bf f7 ff fc 3c f7"
            );
        }
    }
    let head = ".arch armv8.1-m.main\n.arch_extension mve\n.arch_extension cdecp0\n.arch_extension cdecp7\n";
    for (src, bytes) in [
        ("vcx1a p7,q7,#4095", "2f fd ff e7"),
        ("vcx2 p7,q6,q1,#18", "34 ec c2 c7"),
        ("vcx3 p0,q1,q2,q3,#15", "b4 ed 56 20"),
        ("vcx2a p0,d1,d5,#63", "3f fd 95 10"),
        ("vcx3a p7,d15,d13,d14,#5", "ad fd 1e f7"),
        ("vcx2 p7,s31,s29,#63", "7f ec be f7"),
    ] {
        assert_eq!(
            hex(&text_for("thumb", &format!("{head}{src}"))),
            bytes,
            "{src}"
        );
    }
}

#[test]
fn cde_requires_the_selected_coprocessor_and_its_register_bank() {
    for cp in 0..8 {
        let head = format!(".arch armv8-m.main\n.arch_extension cdecp{cp}\n");
        assert_eq!(
            text_for("thumb", &format!("{head}cx1 p{cp},r2,0")),
            [0, 0xee, 0, 0x20 | cp]
        );
        errors_for("thumb", &format!("{head}cx1 p{},r2,0", cp ^ 1));
        errors_for("thumb", &format!("{head}mcr p{cp},0,r1,c1,c2"));
        errors_for(
            "thumb",
            &format!("{head}.arch armv8-m.main\ncx1 p{cp},r2,0"),
        );
    }
    for src in [
        "cx1 p0,r2,0",
        ".arch_extension cdecp0\nvcx1 p0,s0,0",
        ".arch_extension fp\n.arch_extension cdecp0\nvcx1 p0,q0,0",
    ] {
        errors_for("thumb", &format!(".arch armv8-m.main\n{src}"));
    }
    let head = ".arch armv8.1-m.main\n.arch_extension cdecp0\n.arch_extension mve\n";
    for src in [
        "cx1 p8,r0,#0",
        "cx1 p1,r0,#0",
        "cx1 p0,r0,#8192",
        "cx1a p0,sp,#0",
        "cx1 p0,pc,#0",
        "cx1d p0,r1,r2,#0",
        "cx1d p0,r10,r9,#0",
        "cx1d p0,r12,r13,#0",
        "cx2d p0,r0,r1,r2,#512",
        "cx3 p0,r1,r2,r3,#64",
        "cx3 p0,r1,r2,r3,#-1",
        "it ne\ncx1ne p0,r0,#1",
        "it ne\nvcx1ane p0,s0,#1",
        "vcx1 p0,s0,#2048",
        "vcx1a p0,q8,#1",
        "vcx1 p0,d16,#1",
        "vcx1 p0,q0[0],#1",
        "vcx1 p0,q0,#4096",
        "vcx2 p0,d0,s0,#1",
        "vcx2a p0,d0,d0,#64",
        "vcx2 p0,q0,q1,#128",
        "vcx3a p0,d1,d2,d3,#8",
        "vcx3 p0,q1,q2,q3,#16",
        "vcx1 p0,r0,#0",
    ] {
        errors_for("thumb", &format!("{head}{src}"));
    }
}

#[test]
fn feature_selection_controls_the_m_profile_register_banks_and_elf_tags() {
    let head = ".arch armv8.1-m.main\n";
    for (selection, suffix) in [
        ("", "06 15 07 4d 09 03"),
        (".arch_extension mve", "06 15 07 4d 09 03 2e 01 30 01"),
        (
            ".arch_extension mve.fp",
            "06 15 07 4d 09 03 0a 08 1b 01 2e 01 30 02",
        ),
        (
            ".arch_extension mve.fp\n.fpu softvfp",
            "06 15 07 4d 09 03 2e 01 30 02",
        ),
        (
            ".fpu softvfp\n.arch_extension mve.fp",
            "06 15 07 4d 09 03 0a 08 1b 01 2e 01 30 02",
        ),
        (".cpu cortex-m55", "06 15 07 4d 09 03 0a 08 2e 01 30 02"),
    ] {
        let asm = assemble_for("thumb", &format!("{head}{selection}\nnop"));
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let tags = hex(&section(&asm, ".ARM.attributes"));
        assert!(tags.ends_with(suffix), "{selection}: {tags}");
    }
    for arch in [
        "armv6-m",
        "armv7-m",
        "armv7e-m",
        "armv8-m.main",
        "armv8.1-m.main",
    ] {
        for body in ["vadd.i32 q0,q1,q2", "vadd.f32 s0,s1,s2", "vldr d0,[r0]"] {
            errors_for("thumb", &format!(".arch {arch}\n{body}"));
        }
    }
    for body in [
        ".arch_extension mve\nvadd.f32 s0,s1,s2",
        ".arch_extension mve.fp\nvadd.f64 d0,d1,d2",
        ".arch_extension fp\nvadd.i32 q0,q1,q2",
        ".arch_extension fp.dp\nvadd.f64 d16,d1,d2",
        ".cpu cortex-m55\nvadd.f64 d16,d1,d2",
    ] {
        errors_for("thumb", &format!("{head}{body}"));
    }
    assert_eq!(
        hex(&text_for(
            "thumb",
            &format!("{head}.arch_extension fp\nvadd.f32 s0,s0,s1")
        )),
        "30 ee 20 0a"
    );
}

#[test]
fn explicit_cpu_options_use_cpu_float_features_and_merge_mfpu() {
    use rsasm::arch::{CpuOption, lookup};
    use rsasm::assembler::{Assembler, Options};
    let run = |cpu, unit: Option<&str>, src| {
        let mut options = Options::new().with_cpu_option(CpuOption::Cpu, cpu);
        if let Some(fpu) = unit {
            options = options.with_cpu_option(CpuOption::Fpu, fpu);
        }
        let mut asm = Assembler::new(lookup("arm").unwrap(), options);
        asm.assemble_str("test.s", src);
        asm.finish();
        asm
    };
    assert!(
        run("arm7tdmi", None, "vadd.f32 s0,s1,s2")
            .diags
            .has_errors()
    );
    assert!(
        run("cortex-m55+nofp", None, "vadd.f32 s0,s1,s2")
            .diags
            .has_errors()
    );
    for (cpu, unit, src, suffix) in [
        (
            "cortex-m55+nofp",
            None,
            "dlstp.32 lr,r0",
            "06 15 07 4d 09 03 2e 01 30 01",
        ),
        (
            "cortex-m55+nomve",
            None,
            "vadd.f64 d0,d1,d2",
            "06 15 07 4d 09 03 0a 08 2e 01",
        ),
        (
            "cortex-a53",
            Some("vfpv2"),
            "vadd.i32 q0,q1,q2",
            "0a 07 0c 03 2a 01 44 03",
        ),
    ] {
        let asm = run(cpu, unit, src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let tags = hex(&section(&asm, ".ARM.attributes"));
        assert!(tags.ends_with(suffix), "{cpu}: {tags}");
    }
}

#[test]
fn thumb1_uses_narrow_rewrites_for_negative_add_and_sub() {
    for arch in ["armv4t", "armv5t", "armv6", "armv6-m", "armv8-m.base"] {
        let src =
            format!(".arch {arch}\nadds r6,#-1\nsubs r7,#-1\nadds r2,r0,#-4\nsubs.n r1,r2,#-3");
        assert_eq!(hex(&text_for("thumb", &src)), "01 3e 01 37 02 1f d1 1c");
        for src in ["adds.w r0,r1,#-1", "adds r2,r1,#-8", "subs r7,#-256"] {
            errors_for("thumb", &format!(".arch {arch}\n{src}"));
        }
    }
}

#[test]
fn armv8_m_baseline_has_movw_and_unconditional_wide_branch() {
    for profile in [".arch armv8-m.base", ".cpu cortex-m23"] {
        for (src, want) in [
            (
                "mov r0,#1\nmov.w r9,#0xff00\nmov r8,#0xffff",
                "40 f2 01 00 4f f6 00 79 4f f6 ff 78",
            ),
            ("movw r9,#0x30\nmovt r9,#0xfff", "40 f2 30 09 c0 f6 ff 79"),
            ("movs r2,#255", "ff 22"),
            ("ldr r9,=3\nldr r2,=65535", "40 f2 03 09 4f f6 ff 72"),
            ("ldr r2,=0x10000", "00 4a 00 00 00 00 01 00"),
            ("b.w .+8\nb .+4096", "00 f0 02 b8 00 f0 fe bf"),
        ] {
            assert_eq!(
                hex(&text_for("thumb", &format!("{profile}\n{src}"))),
                want,
                "{profile} {src}"
            );
        }
        for src in [
            "mov.w r9,r0",
            "movs.w r0,#1",
            "mov r0,#-1",
            "mov r0,#0x10000",
            "mov.n r1,#1",
            "ldr.w r2,=1",
            "ldr r2,[r9]",
            "bne .+1024",
            "beq.w .+8",
            "cmp.w r1,#1",
        ] {
            errors_for("thumb", &format!("{profile}\n{src}"));
        }
    }
    for src in ["mov.w r1,#0x1234", "b.w .+8", "b .+4096"] {
        errors_for("thumb", &format!(".arch armv6-m\n{src}"));
    }
}

#[test]
fn branch_relocations_follow_available_widths_and_explicit_suffixes() {
    for (arch, expected) in [
        ("armv6-m", [102, 103, 102, 103]),
        ("armv8-m.base", [30, 103, 102, 103]),
        ("armv7-m", [30, 51, 102, 103]),
    ] {
        let src = format!(".arch {arch}\nb ext\nbeq ext\nb.n ext\nbne.n ext");
        let asm = assemble_for("thumb", &src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let kinds: Vec<_> = asm.relocs.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, expected, "{arch}");
    }
}

#[test]
fn thumb_nop_hints_and_m_profile_interrupt_masks() {
    for (src, want) in [
        (".arch armv4t\nnop {0}\nnop.n {12}", "c0 46 c0 46"),
        (
            ".arch armv7-m\nnop {0}\nnop.n {12}\nnop {16}\nnop.w {7}\nnop {255}",
            "00 bf c0 bf af f3 10 80 af f3 07 80 af f3 ff 80",
        ),
        (
            ".arch armv6-m\ncpsie i\ncpsid f\ncpsid if",
            "62 b6 71 b6 73 b6",
        ),
        (".arch armv7-a\ncpsie a\ncpsid.w i", "64 b6 af f3 40 86"),
    ] {
        assert_eq!(hex(&text_for("thumb", src)), want, "{src}");
    }
    for src in [
        ".arch armv4t\nnop {16}",
        ".arch armv6-m\ncpsid a",
        ".arch armv7-m\ncpsie aif",
        ".arch armv8-m.main\ncpsid.w i",
        ".arch armv7-m\ncpsie i,#17",
        "nop #2",
        "nop {256}",
        "nop.n {16}",
        "nop {-1}",
    ] {
        errors_for("thumb", src);
    }
}

#[test]
fn clear_core_vector_and_status_registers() {
    let arch = ".arch armv8.1-m.main";
    for (src, expected) in [
        ("clrm {r0,r2}", "9f e8 05 00"),
        ("clrm {apsr}", "9f e8 00 80"),
        ("clrm {r0-r12,lr,apsr}", "9f e8 ff df"),
        ("clrm {APSR,r0}", "9f e8 01 80"),
        ("it eq\nclrmeq {r4}", "08 bf 9f e8 10 00"),
        ("vscclrm {vpr}", "9f ec 00 0b"),
        ("vscclrm {s1-s4,VPR}", "df ec 04 0a"),
        ("vscclrm {s2-s3,s4-s6,vpr}", "9f ec 05 1a"),
        ("vscclrm {d1-d4,vpr}", "9f ec 08 1b"),
        ("vscclrm {d0-d15,vpr}", "9f ec 20 0b"),
        ("vscclrm {s0-s31,vpr}", "9f ec 20 0a"),
        ("it ne\nvscclrmne {s3,vpr}", "18 bf df ec 01 1a"),
    ] {
        assert_eq!(
            hex(&text_for("thumb", &format!("{arch}\n{src}"))),
            expected,
            "{src}"
        );
    }
    for src in [
        "clrm {}",
        "clrm {sp}",
        "clrm {pc}",
        "clrm {r12-lr}",
        "clrm {r2-r1}",
        "clrm {vpr}",
        "clrm.n {apsr}",
        "clrm {r0!}",
        "clrm {r1}^",
        "vscclrm {}",
        "vscclrm {s0}",
        "vscclrm {s0,d1,vpr}",
        "vscclrm {s0-d1,vpr}",
        "vscclrm {s0,s2,vpr}",
        "vscclrm {d16,vpr}",
        "vscclrm {s0[0],vpr}",
        "vscclrm {vpr,s0}",
        "vscclrm {s0,vpr,}",
    ] {
        errors_for("thumb", &format!("{arch}\n{src}"));
    }
    errors_for("thumb", ".arch armv8-m.main\nclrm {r0}");
    errors_for("thumb", ".arch armv8-m.main\nvscclrm {vpr}");
}

#[test]
fn context_register_loads_and_stores_use_seven_scaled_bits() {
    let arch = ".arch armv8.1-m.main";
    for (src, expected) in [
        ("vldr fpscr,[r2,#128]", "92 ed a0 2f"),
        ("vstr fpscr_nzcvqc,[sp,#-508]!", "2d ed ff 4f"),
        ("vldr VPR,[r3,#4]", "d3 ed 81 8f"),
        ("vstr p0,[r0],#8", "e0 ec 82 af"),
        ("vstr FPCXT_NS,[sp,#-4]!", "6d ed 81 cf"),
        ("vldr fpcxt_s,[sp],#4", "fd ec 81 ef"),
        ("it ge\nvldrge fpcxts,[r3]", "a8 bf d3 ed 80 ef"),
    ] {
        assert_eq!(
            hex(&text_for("thumb", &format!("{arch}\n{src}"))),
            expected,
            "{src}"
        );
    }
    for src in [
        "vldr apsr,[r2]",
        "vstr fpscr,[r2,#2]",
        "vldr p0,[r2],#-512",
        "vldr vpr,[r2,#512]!",
        "vstr vpr,[pc,#8]",
        "vstr vpr,[r0,r1]",
        "vldr fpcxtns,[r1:64]",
        "vldr fpcxtns,label",
        "vldr.n fpcxts,[r3]",
        "vldr.32 fpscr,[r2]",
    ] {
        errors_for("thumb", &format!("{arch}\n{src}"));
    }
    errors_for(
        "thumb",
        ".arch armv8-m.main\n.arch_extension fp\nvstr fpscr,[r2]",
    );
    errors_for("arm", "vldr fpscr,[r2]");
}
