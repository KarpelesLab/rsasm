//! Instruction fields from Power ISA 3.1C and approved OpenPOWER RFCs.
//! The byte vectors also agree with GNU as 2.47 under -mfuture.

#![cfg(feature = "powerpc")]

mod common;
use common::*;

fn words(cases: &[(&str, &str)]) {
    for (instruction, want) in cases {
        let got = text_for("powerpc64", &format!("{instruction}\n"));
        assert_eq!(hex(&got).replace(' ', ""), *want, "{instruction}");
        // Each word is byte-swapped independently, including a prefix.
        let mut little = got;
        for word in little.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        assert_eq!(
            text_for("powerpc64le", &format!("{instruction}\n")),
            little,
            "{instruction}"
        );
    }
}

fn reject(cases: &[(&str, &str)]) {
    for (instruction, expected) in cases {
        let msg = errors_for("powerpc64", &format!("{instruction}\n"));
        assert!(
            msg.contains(expected),
            "{instruction} expected {expected}, got {msg}"
        );
    }
}

#[test]
fn mma_accumulators_and_masked_outer_products() {
    // Power ISA 3.1C, Book I §7.6.2.12. A GER writes AT and uses both
    // extension bits. PMSK has 2, 4 or 8 bits, while f64 has a two-bit YMSK.
    words(&[
        ("xxmfacc %a0", "7c000162"),
        ("xxmtacc acc3", "7d810162"),
        ("xxsetaccz 7", "7f830162"),
        ("xvi8ger4 a1,vs3,vs63", "ec83f81a"),
        ("xvf64gernp 7,62,57", "ef9ecbd6"),
        ("pmxvf64ger 3,36,49,10,3", "079000aced8489de"),
        ("pmxvi8ger4 6,55,53,11,9,12", "0790c0b9ef17a81e"),
        ("pmxvi4ger8 5,0,34,2,9,236", "0790ec29ee80111a"),
        // RFC02653 permits source registers independent of the accumulator.
        ("dmxvi8ger4 0,0,2", "ec001018"),
    ]);
    reject(&[
        ("xxmfacc 8", "0 to 7"),
        ("xxmfacc r2", "MMA accumulator"),
        ("xvi8ger4 3,12,34", "overlaps accumulator a3"),
        ("pmxvi8ger4 3,47,15,0,0,0", "overlaps accumulator a3"),
        ("xvf64ger 0,63,33", "even-numbered"),
        ("pmxvf64ger 3,36,49,10,4", "0 to 3"),
        ("pmxvi8ger4 6,55,53,11,9,16", "0 to 15"),
        ("pmxvi4ger8 5,0,34,2,9,256", "0 to 255"),
    ]);
}

#[test]
fn vsx_aes_pairs_and_galois_field_selector() {
    // RFC02657, Figures 1 and 2. M = m0 || m1 with m0 in bit 15 and
    // m1 in bit 20. LLVM 22 exchanges them for the 192- and 256-bit forms.
    words(&[
        ("xxaes128encp 2,4,6", "f0443610"),
        ("xxaes192encp 2,4,6", "f0443e10"),
        ("xxaes256encp 2,4,6", "f0453610"),
        ("xxaesencp 2,4,6,1", "f0443e10"),
        ("xxaesencp 2,4,6,2", "f0453610"),
        ("xxaesgenlkp 60,62,2", "f3a1f692"),
        ("xxaesdecp 34,36,38,1", "f0643e56"),
        ("xxgfmul128gcm 63,33,27", "f3e1ded5"),
        ("xxgfmul128xts 63,33,27", "f3e1dfd5"),
        ("xxgfmul128 63,33,27,1", "f3e1dfd5"),
    ]);
    reject(&[
        ("xxaesencp 2,4,6,3", "0 to 2"),
        ("xxaesdecp 2,5,6,1", "even-numbered"),
        ("xxaesgenlkp 60,63,0", "even-numbered"),
        ("xxgfmul128 1,2,3,2", "0 to 1"),
    ]);
}

#[test]
fn decimal_floating_point_uses_pairs_only_for_quad_operands() {
    // Book I §5. The significance count in drrndq uses a single FPR while its
    // destination and significand each use an even-odd pair.
    words(&[
        ("dadd f3,f2,f1", "ec620804"),
        ("daddq. f2,f4,f6", "fc443005"),
        ("dquaiq. -16,8,10,3", "fd105687"),
        ("dtstsfiq cr4,63,28", "fe3fe546"),
        ("dcffixqq f16,v31", "fe00ffc4"),
        ("dctfixqq v31,f30", "ffe1f7c4"),
        ("drrndq 6,3,30,3", "fcc3f646"),
        ("ddedpdq 3,2,30", "fc58f284"),
    ]);
    reject(&[
        ("daddq 1,2,4", "even-numbered"),
        ("dcmpoq 0,3,4", "even-numbered"),
        ("drrndq 6,3,31,3", "even-numbered"),
        ("dquaiq 16,8,10,3", "-16 to 15"),
        ("dtstsfiq 0,64,2", "0 to 63"),
        ("dctfixqq f2,f4", "vector register"),
    ]);
}

#[test]
fn quadword_gpr_pairs_and_displacements() {
    // Book I §3.3 and Book II §4.6. The excluded register is RTp itself.
    // RTp+1 is legal as an address register, as are both halves on stores.
    words(&[
        ("lq 2,16(3)", "e0430010"),
        ("stq 30,-4(1)", "fbc1fffe"),
        ("lqarx r2,r3,r5", "7c432a28"),
        ("lqarx 2,3,5,1", "7c432a29"),
        ("stqcx. 30,0,30", "7fc0f16d"),
        ("plq 30,-5(3),0", "0403ffffe3c3fffb"),
        ("plq 2,16", "04100000e0400010"),
        ("pstq 0,1(2)", "04000000f0020001"),
        ("pld 5,16", "04100000e4a00010"),
    ]);
    reject(&[
        ("lq 0,0(0)", "must differ"),
        ("lqarx 4,4,3", "must differ"),
        ("lqarx 4,3,4", "must differ"),
        ("plq 0,4", "must differ"),
        ("plq 4,0(4)", "must differ"),
        ("stqcx. 3,4,5", "even-numbered"),
        ("lq 2,4(3)", "multiple of 16"),
        ("stq 2,2(3)", "multiple of 4"),
        ("pstq 2,0(3),1", "base register"),
        ("plq 2,16,1", "memory operand"),
    ]);
    for src in [
        "lq 2,16(3)",
        "stq 2,4(3)",
        "lqarx 2,3,4",
        "stqcx. 2,3,4",
        "plq 2,16",
        "pstq 2,16",
    ] {
        assert!(errors_for("powerpc", &format!("{src}\n")).contains("64-bit instruction"));
    }
}

#[test]
fn prefixed_and_halfword_quadword_relocations() {
    for arch in ["powerpc64", "powerpc64le"] {
        let asm = assemble_for(
            arch,
            "plq 2,sym@pcrel\npstq 2,sym(3)\nlq 2,sym@l(3)\nstq 2,sym(3)\n",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let relocations: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
        let half = if arch == "powerpc64" { 2 } else { 0 };
        assert_eq!(
            relocations,
            [(0, 132), (8, 128), (16 + half, 57), (20 + half, 56)]
        );
    }
}

#[test]
fn branch_to_tar_and_hints() {
    // Power ISA 3.1C Book I, Figures 2.5–2.7. The direction suffix changes
    // the BO field while the explicit target hint selects BH independently.
    words(&[
        ("bctar 12,2", "4d820460"),
        ("bctarl 16,0,3", "4e001c61"),
        ("btar", "4e800460"),
        ("btarl 3", "4e801c61"),
        ("beqtar cr5", "4d960460"),
        ("beqtar 5,3", "4d961c60"),
        ("bnetarl- cr7,3", "4cde1c61"),
        ("bdnztar+", "4f200460"),
        ("bdnzttarl 11,3", "4d0b1c61"),
        ("bctar+ 4,2,3", "4ce21c60"),
        ("blr 1", "4e800820"),
    ]);
    reject(&[
        ("bctar 5,0", "reserved conditional branch"),
        ("bctar 12,32", "0 to 31"),
        ("bctar 12,0,1", "reserved branch hint"),
        ("btar 2", "reserved branch hint"),
        ("bcctr 12,0,1", "reserved branch hint"),
        ("bclr 12,0,2", "reserved branch hint"),
        ("btar+", "unconditional branch"),
        ("bctar+ 14,2", "conflicts"),
    ]);
    assert!(errors_for("ppc603", "btar\n").contains("not available"));
}

#[test]
fn system_registers_translation_and_event_return() {
    words(&[
        ("stop", "4c0002e4"),
        ("slbieg 19,28", "7e60e3a4"),
        ("mfdscr r5", "7cb102a6"),
        ("mtdscr r9", "7d3103a6"),
        ("mftar 17", "7e2fcaa6"),
        ("mttar 12", "7d8fcba6"),
        ("mfpsscr 30", "7fd7caa6"),
        ("mtsle 1", "7c200126"),
        ("mfbhrbe 17,1023", "7e3ffa5c"),
        ("tlbie 4,5,2,1,0", "7caa2264"),
        ("tlbiel 3", "7c001a24"),
        ("tlbiel 3,4,1,1,1", "7c871a24"),
        ("rfebb", "4c000924"),
        ("rfebb 0", "4c000124"),
    ]);
    reject(&[
        ("mfbhrbe 0,1024", "0 to 1023"),
        ("rfebb 2", "0 to 1"),
        ("slbia 5", "reserved SLB"),
        ("tlbiel", "1 to 5"),
        ("tlbie 0,1,4", "0 to 3"),
        ("tlbiel 0,1,0,1,2", "0 to 1"),
    ]);
    // The embedded variant uses a different primary extension for wait.
    assert_eq!(hex(&text_for("e500mc", "wait\n")), "7c 00 00 7c");
    assert!(errors_for("ppc603", "stop\n").contains("not available"));
}

#[test]
fn cache_wait_sync_and_hash_offsets() {
    // Book I §3.3 and Book III §5.4. DW is scaled by eight with an
    // implicit negative sign and DX in the low bit of the instruction.
    words(&[
        ("hashst 0,-8(1)", "7fe105a5"),
        ("hashchk 10,-256(31)", "7c1f55e5"),
        ("hashstp 6,-512(3)", "7c033524"),
        ("hashchkp 6,-264(3)", "7fe33564"),
        ("waitasec", "7c00003c"), // GNU as -mpower8
        ("wait 2", "7c40003c"),
        ("sync 5", "7ca004ac"),
        ("sync 1,1", "7c2104ac"),
        ("stncisync", "7c2104ac"),
        ("dcbf 4,3,6", "7cc418ac"),
        ("dcbtds 4,5", "7d042a2c"),
        ("dcbtds 4,5,15", "7de42a2c"),
        ("dcbtct 4,5,7", "7ce42a2c"),
    ]);
    reject(&[
        ("hashst 3,-8(0)", "nonzero"),
        ("hashchk 3,-520(4)", "-512 to -8"),
        ("hashchkp 3,-4(4)", "multiple of 8"),
        ("hashstp 3,0(4)", "-512 to -8"),
        ("hashst 3,(4)", "-512 to -8"),
        ("hashst 3,sym(4)", "-512 to -8"),
        ("sync 3", "reserved L"),
        ("wait 3", "0 to 2"),
        ("wait 2,1", "period must be zero"),
        ("dcbf 1,2,5", "reserved L"),
        ("dcbtds 4,5,7", "8 to 15"),
        ("dcbtstct 4,5,8", "0 to 7"),
    ]);
}

#[test]
fn atomic_functions_reservations_and_transactions() {
    words(&[
        ("lwat 3,0,16", "7c60848c"),
        ("ldat 3,4,28", "7c64e4cc"),
        ("stdat 3,4,24", "7c64c5cc"),
        ("lbarx 2,3,4,1", "7c432069"),
        ("sthcx. 2,3,4", "7c4325ad"),
        ("lwarx 2,3,4,1", "7c432029"),
        ("ldarx 2,3,4,1", "7c4320a9"),
        ("tbegin. 1", "7c20051d"),
        ("tend.", "7c00055d"),
        ("tabortwci. 15,7,-16", "7de7869d"),
        ("tsuspend.", "7c0005dd"),
        ("tcheck cr5", "7e80059c"),
    ]);
    reject(&[
        ("lwat 3,4,9", "reserved atomic"),
        ("ldat 3,4,29", "reserved atomic"),
        ("stwat 3,4,8", "reserved atomic"),
        ("stdat 3,4,16", "reserved atomic"),
        ("lharx 1,2,3,2", "0 to 1"),
        ("tabortwci. 15,7,-17", "-16 to 15"),
    ]);
}

#[test]
fn thread_local_data_uses_the_low_abi_field() {
    let data = ".data\n.quad x@tprel,y@dtprel,z@dtpmod\n.long x@tprel@l\n.quad y@dtprel@ha\n.short z@got@tlsgd@l\n";
    for (arch, offsets) in [
        ("powerpc", [4, 12, 20, 26, 34, 36]),
        ("powerpc64", [0, 8, 16, 26, 34, 36]),
        ("powerpc64le", [0, 8, 16, 24, 28, 36]),
    ] {
        let asm = assemble_for(arch, data);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(section(&asm, ".data"), vec![0; 38]);
        let relocations: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
        let expected: Vec<_> = offsets.into_iter().zip([73, 78, 68, 70, 77, 80]).collect();
        assert_eq!(relocations, expected, "{arch}");
    }
    // A narrower container still cannot hold the ABI relocation.
    reject(&[
        (".long x@tprel", "4-byte data field"),
        (".short x@dtprel", "2-byte data field"),
        (".byte x@tprel@l", "1-byte data field"),
        (".long 2@tprel@l", "needs a symbol"),
    ]);
    assert!(errors_for("powerpc", ".quad 2@tprel\n").contains("needs a symbol"));
    assert!(errors_for("powerpc", ".quad x@tprel@higher\n").contains("8-byte data field"));
}

#[test]
fn prefixed_halfword_relocations_cover_the_suffix_in_either_byte_order() {
    let source = "\
        paddi 3,13,x@tprel@l\n\
        pld 4,x@dtprel@ha(5)\n\
        paddi 5,13,x@tprel@higher\n\
        pstd 4,x@got@dtprel@l(13)\n\
        paddi 3,4,y@toc@l\n\
        paddi 4,5,y@higher\n\
        paddi 5,13,x@tprel\n";
    for (arch, low) in [("powerpc64", 6), ("powerpc64le", 4)] {
        let asm = assemble_for(arch, source);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let relocations: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
        assert_eq!(
            relocations,
            [
                (low, 70),
                (8 + low, 77),
                (16 + low, 97),
                (24 + low, 92),
                (32 + low, 48),
                (40 + low, 39),
                (48, 146),
            ],
            "{arch}"
        );
    }
    reject(&[
        ("paddi 3,0,x@tprel@l,1", "must be 0"),
        ("pld 3,x@got@dtprel@ha(0),1", "must be 0"),
        ("paddi 3,13,1@tprel@l", "needs a symbol"),
        ("paddi 3,13,x@tprel@wrong", "not supported here"),
    ]);
}

#[test]
fn prefixed_address_parts_split_at_bit_34() {
    let src = "here:\npli 3,here@l\npli 3,here@h\npli 3,here@ha\n";
    for arch in ["powerpc64", "powerpc64le"] {
        let asm = assemble_for(arch, src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.kind))
                .collect::<Vec<_>>(),
            [(0, 129), (8, 130), (16, 131)]
        );
        let linked = assemble_flat_for(arch, src, 0x6_0000_1240);
        assert!(
            !linked.diags.has_errors(),
            "{}",
            linked.diags.render(&linked.sm, false)
        );
        let expected = text_for(arch, "pli 3,-8589929920\npli 3,1\npli 3,2\n");
        assert_eq!(section(&linked, ".text"), expected);
    }
    words(&[
        ("paddi 3,13,0x123456789abcdef0@l", "0603ffff386ddef0"),
        ("paddi 3,13,0x123456789abcdef0@h", "0603ffff386d9abc"),
        ("paddi 3,13,0x123456789abcdef0@ha", "0603ffff386d9abd"),
    ]);
}
