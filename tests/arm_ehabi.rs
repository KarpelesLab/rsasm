//! Verify the Arm EHABI32 object producer interface, including the
//! associated code section and the semantics of both compact formats.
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
        ".fnstart\n.vsave {s0-s3}\n.fnend",
        ".fnstart\n.pad #-300000\n.fnend",
    ] {
        errors_for("arm", src);
    }
}
