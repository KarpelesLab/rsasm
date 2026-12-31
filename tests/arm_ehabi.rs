//! Verify the Arm EHABI32 object producer interface, including the
//! associated code section, compact formats and generic personalities.
#![cfg(feature = "arm")]

mod common;
use common::*;
use rsasm::assembler::Assembler;

fn object(src: &str) -> Assembler {
    let asm = assemble_for("arm", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

#[test]
fn index_entries_reference_their_code_in_order() {
    let asm = object(
        ".text\nf:\n.fnstart\n.save {r4, lr}\npush {r4, lr}\npop {r4, pc}\n.fnend\n\
                      g:\n.fnstart\n.save {r11, lr}\nbx lr\n.cantunwind\n.fnend\n\
                      .section .text.t,\"ax\",%progbits\n.thumb\n.thumb_func\nt:\n.fnstart\nbx lr\n.cantunwind\n.fnend\n",
    );
    // REL addends are byte offsets. 0xa8 restores r4 and LR. 1 suppresses
    // unwinding and carries no reference to a personality routine.
    assert_eq!(words(&section(&asm, ".ARM.exidx")), [0, 0x80a8_b0b0, 8, 1]);
    assert_eq!(words(&section(&asm, ".ARM.exidx.text.t")), [0, 1]);
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| {
            (
                r.offset,
                r.kind,
                asm.interner.get(asm.symbols.get(r.symbol.unwrap()).name),
            )
        })
        .collect();
    assert_eq!(
        relocs,
        [
            (0, 0, "__aeabi_unwind_cpp_pr0"),
            (0, 42, ".text"),
            (8, 42, ".text"),
            (0, 42, ".text.t")
        ]
    );

    // AAELF32 requires SHT_ARM_EXIDX with SHF_ALLOC | SHF_LINK_ORDER.
    // Inspect the serialized headers so the check includes sh_link.
    let elf = rsasm::output::elf::build(&asm).unwrap();
    let shoff = u32::from_le_bytes(elf[32..36].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes(elf[48..50].try_into().unwrap()) as usize;
    let headers: Vec<_> = elf[shoff..]
        .as_chunks::<40>()
        .0
        .iter()
        .take(count)
        .map(|w| words(w))
        .collect();
    let idx: Vec<_> = headers.iter().filter(|h| h[1] == 0x7000_0001).collect();
    assert_eq!(idx.len(), 2);
    for h in &idx {
        assert_eq!(h[2], 0x82);
        assert_eq!(h[8], 4);
        let code = &headers[h[6] as usize];
        assert_eq!(code[2] & 6, 6);
    }
    assert_ne!(idx[0][6], idx[1][6]);
    assert_eq!(headers[idx[0][6] as usize][5], 12);
}

#[test]
fn frame_pointer_recovers_the_saved_stack_position() {
    let asm = object(".fnstart\n.save {r11,lr}\n.setfp fp,sp,#0\n.pad #32\nbx lr\n.fnend\n");
    // vsp = r11 skips the pad. Pop r11 and LR, then implicit Finish.
    assert_eq!(words(&section(&asm, ".ARM.exidx")), [0, 0x809b_8480]);
}

#[test]
fn long_program_uses_prel31_and_a_terminated_descriptor_list() {
    let asm = object(".fnstart\n.save {r4-r5,lr}\n.vsave {d8-d11}\n.pad #524\nbx lr\n.fnend\n");
    // Personality 1, one extra instruction word. Add 0x204 + 2*4 to
    // vsp, pop d8-d11, pop r4-r5 and LR, then Finish.
    assert_eq!(
        words(&section(&asm, ".ARM.extab")),
        [0x8101_b202, 0xd3a9_b0b0, 0]
    );
    assert_eq!(words(&section(&asm, ".ARM.exidx")), [0, 0]);
    let has_reloc = |at, ty, name| {
        asm.relocs.iter().any(|r| {
            r.offset == at
                && r.kind == ty
                && asm.interner.get(asm.symbols.get(r.symbol.unwrap()).name) == name
        })
    };
    assert!(has_reloc(0, 0, "__aeabi_unwind_cpp_pr1"));
    assert!(has_reloc(4, 42, ".ARM.extab"));
}

#[test]
fn custom_personality_and_language_data_share_an_extab_entry() {
    let asm = object(
        ".thumb\n.thumb_func\nf:\n.fnstart\n.save {r4-r7, lr}\n.pad #32\n.save {r8-r10}\n\
         .Lcall:\nbl work\n.Lend:\nbx lr\n.personality __gxx_personality_v0\n.handlerdata\n\
         .uleb128 .Ltypes-.Lheader\n.Lheader:\n.uleb128 .Lend-.Lcall\n.p2align 2\n\
         .Ltypes:\n.long _ZTIi(target2)\n.word handler(prel31)\n.fnend\n\
         g:\n.fnstart\nbx lr\n.personality custom\n.fnend\n",
    );
    // Generic routines get a PREL31 pointer and a three-byte first word,
    // without the standard personality dependency or descriptor terminator.
    assert_eq!(words(&section(&asm, ".ARM.exidx")), [0, 0, 6, 24]);
    assert_eq!(
        words(&section(&asm, ".ARM.extab")),
        [0, 0x0180_7007, 0xabb0_b0b0, 0x0403, 0, 0, 0, 0x00b0_b0b0]
    );
    assert_eq!(section(&asm, ".text").len(), 8);
    let ext = asm
        .sections
        .iter()
        .find(|s| asm.interner.get(s.name) == ".ARM.extab")
        .unwrap();
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| r.section == ext.id)
        .map(|r| {
            (
                r.offset,
                r.kind,
                asm.interner.get(asm.symbols.get(r.symbol.unwrap()).name),
            )
        })
        .collect();
    assert_eq!(
        relocs,
        [
            (0, 42, "__gxx_personality_v0"),
            (16, 41, "_ZTIi"),
            (20, 42, "handler"),
            (24, 42, "custom"),
        ]
    );
    assert!(asm.relocs.iter().all(|r| r.kind != 0));
}

#[test]
fn compact_personality_selection_and_descriptor_alignment() {
    let asm = object(
        ".fnstart\nbx lr\n.personalityindex 0\n.fnend\n\
         .fnstart\nbx lr\n.personalityindex 1\n.fnend\n\
         .fnstart\nbx lr\n.personalityindex (1+1)\n.handlerdata\n.byte 1\n.fnend\n\
         .fnstart\nbx lr\n.handlerdata\n.byte 2\n.fnend\n",
    );
    assert_eq!(
        words(&section(&asm, ".ARM.exidx")),
        [0, 0x80b0_b0b0, 4, 0, 8, 8, 12, 16]
    );
    let ext = section(&asm, ".ARM.extab");
    // PR1 gets its empty descriptor list. The other two provide their own
    // data. Only the beginning of an entry is padded to a word boundary.
    assert_eq!(words(&ext), [0x8100_b0b0, 0, 0x8200_b0b0, 1, 0x80b0_b0b0]);
    assert_eq!(&ext[20..], [2]);
    let refs: Vec<_> = asm
        .relocs
        .iter()
        .filter(|r| r.kind == 0)
        .map(|r| asm.interner.get(asm.symbols.get(r.symbol.unwrap()).name))
        .collect();
    assert_eq!(
        refs,
        [
            "__aeabi_unwind_cpp_pr0",
            "__aeabi_unwind_cpp_pr1",
            "__aeabi_unwind_cpp_pr2",
            "__aeabi_unwind_cpp_pr0"
        ]
    );
}

#[test]
fn tables_inherit_the_code_group_or_gnu_linkonce_key() {
    let asm = object(
        ".section .text.f,\"axG\",%progbits,f,comdat\nf:\n.fnstart\nbx lr\n\
         .personality foo\n.handlerdata\n.word 0\n.fnend\n\
         .section .gnu.linkonce.t.g,\"ax\"\ng:\n.fnstart\nbx lr\n.personalityindex 2\n.fnend\n",
    );
    for name in [".ARM.exidx.text.f", ".ARM.extab.text.f"] {
        let table = asm
            .sections
            .iter()
            .find(|s| asm.interner.get(s.name) == name)
            .unwrap();
        assert!(table.flags.group);
        assert_eq!(asm.interner.get(table.group.unwrap()), "f");
    }
    assert_eq!(words(&section(&asm, ".gnu.linkonce.armexidx.g")), [0, 0]);
    assert_eq!(
        words(&section(&asm, ".gnu.linkonce.armextab.g")),
        [0x8200_b0b0, 0]
    );
    rsasm::output::elf::build(&asm).unwrap();
}

#[test]
fn saved_stack_pointers_track_intermediate_offsets_and_later_saves() {
    let asm = object(
        ".fnstart\n.movsp r7,#8\n.pad #4\n.setfp fp,r7,#4\nbx lr\n.fnend\n\
         .fnstart\n.setfp r7,sp,#4\n.setfp r8,r7,#4\nbx lr\n.fnend\n\
         .fnstart\n.save {r4,lr}\n.movsp r7,#8\n.save {r7,lr}\n.setfp fp,r7,#4\nbx lr\n.fnend\n",
    );
    assert_eq!(
        words(&section(&asm, ".ARM.exidx")),
        [0, 0x809b_4297, 4, 0x8098_41b0, 8, 0]
    );
    // Set vsp from fp and subtract 20 to recover the later r7/LR save.
    // The restored r7 supplies vsp for the earlier r4/LR save.
    assert_eq!(
        words(&section(&asm, ".ARM.extab")),
        [0x8101_9b44, 0x8408_97a8, 0]
    );
}

#[test]
fn vector_banks_legacy_saves_and_return_address_authentication() {
    for (prologue, first, second) in [
        // D15 and D16 live in separate unwind opcode ranges.
        (".vsave {d12-d17}", 0x8101_c9c3, 0xc801_b0b0),
        (".vsave {d0-d31}", 0x8101_c90f, 0xc80f_b0b0),
        (".vsave {q0-q15}", 0x8101_c90f, 0xc80f_b0b0),
        // FSTMFDX contributes an extra word to the saved stack depth.
        (".setfp fp,sp\n.save {d4-d7}", 0x8101_9b48, 0xb343_b0b0),
        (".setfp fp,sp\n.vsave {d4-d7}", 0x8101_9b47, 0xc943_b0b0),
        // Restore r4-r7, the authentication code, then LR, and record SP.
        (
            ".pacspval\n.save {r4-r7,ra_auth_code,lr}",
            0x8101_a3b4,
            0x8400_b5b0,
        ),
    ] {
        let asm = object(&format!(".fnstart\n{prologue}\nbx lr\n.fnend\n"));
        assert_eq!(
            words(&section(&asm, ".ARM.extab")),
            [first, second, 0],
            "{prologue}"
        );
    }
}

#[test]
fn raw_unwind_groups_keep_their_byte_order_and_account_for_stack_depth() {
    let asm = object(
        ".fnstart\n.unwind_raw 0,1,2,3,4\n.unwind_raw 0,5,6\nbx lr\n.fnend\n\
         .fnstart\n.setfp fp,sp\n.unwind_raw 8,0xb1,3\nbx lr\n.fnend\n",
    );
    assert_eq!(
        words(&section(&asm, ".ARM.extab")),
        [0x8101_0506, 0x0102_0304, 0, 0x8101_9b41, 0xb103_b0b0, 0,]
    );
}

#[test]
fn raw_program_limits_include_the_personality_specific_header() {
    let source = |personality: &str, n| {
        format!(
            ".fnstart\n{personality}\n.unwind_raw 0{}\nbx lr\n.fnend\n",
            ",0xb0".repeat(n)
        )
    };
    let compact = object(&source(".personalityindex 1", 1022));
    let generic = object(&source(".personality custom", 1023));
    assert_eq!(words(&section(&compact, ".ARM.extab"))[0], 0x81ff_b0b0);
    assert_eq!(words(&section(&generic, ".ARM.extab"))[1], 0xffb0_b0b0);
    errors_for("arm", &source(".personalityindex 2", 1023));
    errors_for("arm", &source(".personality custom", 1024));
}

#[test]
fn malformed_or_unrepresentable_annotations_are_errors() {
    for src in [
        ".fnend",
        ".fnstart",
        ".fnstart\n.fnstart\n.fnend",
        ".fnstart\n.data\n.fnend",
        ".cantunwind",
        ".save {r4,lr}",
        ".fnstart\n.save {r7-r4}\n.fnend",
        ".fnstart\n.pad #1\n.fnend",
        ".fnstart\n.pad #unknown\n.fnend",
        ".fnstart\n.setfp pc,sp\n.fnend",
        ".fnstart\n.setfp r4,r5\n.fnend",
        ".fnstart\n.movsp sp\n.fnend",
        ".fnstart\n.movsp pc\n.fnend",
        ".fnstart\n.movsp r7,#2\n.fnend",
        ".fnstart\n.movsp r7\n.movsp r8\n.fnend",
        ".fnstart\n.setfp r7,sp\n.movsp r8\n.fnend",
        ".fnstart\n.movsp r7\n.setfp r8,r6\n.cantunwind\n.fnend",
        ".fnstart\n.movsp r7\n.setfp r8,r7\n.setfp r9,r7\n.fnend",
        ".fnstart\n.unwind_raw 0\n.fnend",
        ".fnstart\n.unwind_raw sym,1\n.fnend",
        ".fnstart\n.unwind_raw 0,sym\n.fnend",
        ".fnstart\n.unwind_raw 0,-1\n.fnend",
        ".fnstart\n.unwind_raw 0,256\n.fnend",
        ".fnstart\n.setfp r7,sp\n.unwind_raw 1,1\n.fnend",
        ".fnstart\n.save {ra_auth_code,ra_auth_code}\n.fnend",
        ".fnstart\n.save {ra_auth_code-r7}\n.fnend",
        ".fnstart\n.save {r4-r7,ra_auth_code,r5}\n.fnend",
        ".fnstart\n.save {d8-d16}\n.fnend",
        ".fnstart\n.vsave {d1,d3}\n.fnend",
        ".fnstart\n.vsave {q1[0]}\n.fnend",
        ".fnstart\n.vsave {s0-s3}\n.fnend",
        ".fnstart\n.pad #-300000\n.fnend",
        ".personality f",
        ".personalityindex 1",
        ".handlerdata",
        ".fnstart\n.personalityindex unknown\n.fnend",
        ".fnstart\n.personalityindex -1\n.fnend",
        ".fnstart\n.personalityindex 3\n.fnend",
        ".fnstart\n.personality 1\n.fnend",
        ".fnstart\n.personality routine+4\n.fnend",
        ".fnstart\n.personality f\n.personalityindex 0\n.fnend",
        ".fnstart\n.cantunwind\n.personality f\n.fnend",
        ".fnstart\n.personalityindex 1\n.cantunwind\n.fnend",
        ".fnstart\n.cantunwind\n.handlerdata\n.fnend",
        ".fnstart\n.handlerdata\n.handlerdata\n.fnend",
        ".fnstart\n.handlerdata\n.save {r4}\n.fnend",
        ".fnstart\n.handlerdata\n.personality f\n.fnend",
        ".fnstart\n.personalityindex 0\n.save {r8}\n.save {r9}\n.fnend",
        ".fnstart\n.personalityindex 0\n.save {r8}\n.save {r9}\n.handlerdata\n.fnend",
    ] {
        errors_for("arm", src);
    }
}
