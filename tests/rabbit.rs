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

#[test]
fn primed_destination_can_be_the_second_operand() {
    for cpu in ["rcm2k", "rcm3k", "rcm4k"] {
        enc(
            cpu,
            "set 3,a'\nres 2,c'\nex de,hl'\nex de',hl'\nex (sp),hl'\nex af,af'",
            "76 cb df 76 cb 91 76 eb 76 e3 76 ed 54 08",
        );
        enc(
            cpu,
            "ld e',e\npop af'\nld a',b\ninc b'\nrr hl'",
            "76 5b 76 f1 76 78 76 04 76 fc",
        );
        enc(
            cpu,
            "altd ld bc,bc\naltd ld bc,de\naltd ld de,bc\naltd ld de,de\naltd ld hl,bc\naltd ld hl,de",
            "ed 49 ed 41 ed 59 ed 51 ed 69 ed 61",
        );
        enc(
            cpu,
            "ld bc',bc\nld bc',de\nld de',bc\nld de',de\nld hl',bc\nld hl',de",
            "ed 49 ed 41 ed 59 ed 51 ed 69 ed 61",
        );
    }
    enc(
        "rcm4k",
        "rl 2,jkhl'\nrrc 4,bcde'\nex bc',hl'\nex jk,hl'\nex jk',hl'\nld px',py+hl",
        "76 fd 69 76 dd 5b 76 ed 74 76 b9 76 ed 7c 76 6d 6e",
    );
}

#[test]
fn prefixes_redirect_flags_or_io_and_shift_operand_fixups() {
    enc(
        "rcm2k",
        "altd add ix,sp\naltd add sp,-3\naltd or iy,de\naltd bool ix\naltd bit 5,b\naltd cp a",
        "76 dd 39 76 27 fd 76 fd ec 76 dd cc 76 cb 68 76 bf",
    );
    enc(
        "rcm3k",
        "ioi ldisr\nioe lddsr\nioi lsidr\nioe lsddr\nioi lsir\nioe lsdr",
        "d3 ed 90 db ed 98 d3 ed d0 db ed d8 d3 ed f0 db ed f8",
    );
    enc(
        "rcm4k",
        "ioi cbm $c3\naltd idet\nioe ld a',(ix-7)\naltd ioi ld jkhl,(label)\nlabel: nop",
        "d3 ed 00 c3 76 5b 76 db dd 7e f9 76 d3 94 10 00 00",
    );
    enc(
        "rcm4k",
        "loop: altd djnz loop\naltd dwjnz loop",
        "76 10 fd 76 ed 10 f9",
    );
}

#[test]
fn a_primed_input_does_not_select_the_alternate_flags() {
    for src in [
        "cp a'",
        "cp a',b",
        "add b'",
        "bit 2,c'",
        "test hl'",
        "ld a,c'",
        "ld pw',123",
        "ld px',bcde",
        "ld py',(sp+4)",
        "ld pz',(htr+hl)",
        "rlc 8,bcde'",
        "altd rra 8,jkhl",
        "altd rrb a,jkhl",
        "altd inc ix",
        "altd ex jkhl,bcde",
        "altd res 2,(hl)",
        "ioi ld pw,(px+hl)",
        "ioi ld (sp+2),hl",
        "ioe ld a',b",
    ] {
        reject("rcm4k", src);
    }
}

#[test]
fn unsupported_register_offsets_cannot_fall_back_to_symbols() {
    for src in [
        "bc: ld a,(ix+bc)",
        "hl: ld a,(hl+2)",
        "sp: ld b,sp+1",
        "de: ld b,(ix-de)",
        "px: ld a,(ix+px)",
        "py: ld pw,px+py",
        "a: ld (iy+a),a",
        "hl: ld bc,(sp+hl)",
    ] {
        reject("rcm4k", src);
    }
    reject("rcm2k", "a: ld a,(ix+a)");
}

#[path = "rabbit/maps.rs"]
mod maps;
