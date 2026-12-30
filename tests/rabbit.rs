//! Rabbit Semiconductor, Rabbit Family of Microprocessors Instruction
//! Reference Manual 019-0098, revision L. Chapter 5 gives opcode maps,
//! including some alternative encodings and mnemonic abbreviations.
#![cfg(feature = "retro")]

mod common;
use common::{assemble_flat_dialect, hex, text_dialect};
use rsasm::lexer::Dialect::EightBit;
use rsasm::section::SectionId;

#[track_caller]
fn enc(cpu: &str, src: &str, expected: &str) {
    assert_eq!(
        hex(&text_dialect(cpu, EightBit, src)),
        expected,
        "{cpu}: {src}"
    );
}

#[track_caller]
fn reject(cpu: &str, src: &str) {
    let asm = assemble_flat_dialect(cpu, EightBit, &format!("    {src}"), 0);
    assert!(asm.diags.has_errors(), "{cpu} accepted {src}");
}

#[test]
fn chapter_five_aliases() {
    for cpu in ["rcm2k", "rcm3k", "rcm4k"] {
        enc(
            cpu,
            "ip 0\nip 1\nip 2\nip 3\nipret\nioip ld a,(hl)\nioep ld (hl),a",
            "ed 46 ed 56 ed 4e ed 5e ed 5d d3 7e db 77",
        );
        reject(cpu, "ip 4");
        reject(cpu, "ioip ioe ld a,(hl)");
    }
    enc(
        "rcm4k",
        "rla 8,bcde\nrla 8,jkhl\nrra 8,bcde\nrra 8,jkhl\nrla\nrra",
        "dd 6f fd 6f dd 7f fd 7f 17 1f",
    );
    reject("rcm3k", "rla 8,bcde");
    reject("rcm4k", "rla 4,bcde");
    reject("rcm4k", "rra 8,hl");
}

#[test]
fn smart_jump_relaxes_for_addresses_and_forward_labels() {
    enc(
        "rcm4k",
        "here: sjp here\nsjp $2345\nsjp $123456",
        "18 fe c3 45 23 c7 56 34 12",
    );
    for (base, padding, bytes) in [
        (0, 127, "18 7f"),
        (0, 128, "c3 83 00"),
        (0x2000, 128, "c3 83 20"),
        (0xff7d, 128, "c7 01 00 01"),
        (0x123400, 127, "18 7f"),
    ] {
        let src = format!("sjp dest\n.space {padding}\ndest: nop");
        let asm = assemble_flat_dialect("rcm4k", EightBit, &src, base);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let bin = asm.section_bytes(SectionId(0));
        assert_eq!(hex(&bin[..bin.len() - padding - 1]), bytes);
    }
    reject("rcm3k", "sjp 0");
    reject("rcm4k", "sjp $1000000");
    reject("rcm4k", "sjp nz,0");
    reject("rcm4k", "sjp (hl)");
}

#[test]
fn native_mode_uses_primary_page_where_available() {
    enc(
        "rcm4k",
        "xor a\nxor a,a\nor a\nor a,a\nxor b\nor b\ncp a\nld a,a\nld e,e\nidet",
        "af af b7 b7 7f a8 7f b0 7f bf 7f 7f 7f 5b 5b",
    );
}
