//! Field layout and relocation chains from André Fachat's o65 v1.3.1.
#![cfg(feature = "retro")]

use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::output::{Format, OutputError, o65};

fn object(cpu: &str, src: &str) -> Result<Vec<u8>, OutputError> {
    let a = arch::lookup(cpu).unwrap();
    let opts = Options::new()
        .with_dialect(a.default_dialect())
        .with_format(Format::O65);
    let mut asm = Assembler::new(a, opts);
    asm.assemble_str("module.s", src);
    asm.finish();
    o65::build(&asm)
}

#[test]
fn exact_object_with_import_export_and_carry() {
    assert_eq!(Format::from_name("o65"), Some(Format::O65));
    let obj = object(
        "6502",
        ".export start\nstart: jsr ext+1\n .byte <ext, >(ext+1)\n",
    )
    .unwrap();
    let mut expected = b"\x01\0o65\0\0\x10".to_vec();
    expected.extend([0, 0, 5, 0]);
    expected.resize(27, 0); // remaining segments, stack, end of options
    expected.extend([0x20, 1, 0, 0, 0]);
    expected.extend(b"\x01\0ext\0");
    expected.extend([
        2, 0x80, 0, 0, // word at offset 1
        2, 0x20, 0, 0, // low byte at 3
        1, 0x40, 0, 0, 1, // high byte at 4, add one to the low byte first
        0, 0, // end of text and data relocations
    ]);
    expected.extend(b"\x01\0start\0\x02\0\0");
    assert_eq!(obj, expected);
}

#[test]
fn relocation_skip_byte_advances_by_254() {
    for (gap, chain) in [
        (253, &[254, 0x82][..]),
        (254, &[255, 1, 0x82]),
        (508, &[255, 255, 1, 0x82]),
    ] {
        let src = format!("base: .res {gap}\n .word base\n");
        let obj = object("6502", &src).unwrap();
        let mut tail = chain.to_vec();
        tail.extend([0; 4]);
        assert!(obj.ends_with(&tail));
    }
}

#[test]
fn segment_ids_and_lengths_include_uninitialized_reservations() {
    let b=object("65c02", ".zeropage\nptr: .res 2\n .bss\ncache: .res 32\n .data\ntable: .word cache\n .text\n lda ptr\n .word table\n").unwrap();
    assert_eq!(&b[6..8], &[0x10, 0x10]);
    assert_eq!([b[10], b[14], b[18], b[22]], [4, 2, 32, 2]);
    assert_eq!(
        &b[27..],
        &[
            0xa5, 0, 0, 0, 0, 0, 0, 0, 2, 0x25, 1, 0x83, 0, 1, 0x84, 0, 0, 0
        ]
    );
}

#[test]
fn native_mode_uses_wide_import_indices_and_bank_carry() {
    for cpu in ["65802", "65816"] {
        let b = object(cpu, " jsl ext\n lda #^(ext+$1234)\n").unwrap();
        assert_eq!(&b[6..8], &[0, 0xb0]);
        assert_eq!(b[12], 6);
        assert_eq!(&b[45..51], &[0x22, 0, 0, 0, 0xa9, 0]);
        assert!(b.ends_with(&[
            2, 0xc0, 0, 0, 0, 0, 4, 0xa0, 0, 0, 0, 0, 0x34, 0x12, 0, 0, 0, 0, 0, 0
        ]));
    }
}

#[test]
fn cpu_codes_and_alignment_follow_the_mode_word() {
    for (name, flags) in [
        ("6502", 0),
        ("65c02", 16),
        ("r65c02", 16),
        ("65sc02", 32),
        ("65ce02", 48),
    ] {
        let b = object(name, " .balign 16\n nop\n").unwrap();
        assert_eq!(&b[6..8], &[flags | 3, 0x10]);
    }
}

#[test]
fn reject_unrepresentable_references_and_sections() {
    for src in [
        " bne external\n",
        " .dword external\n",
        " .zeropage\n .byte 1\n",
        " .zeropage\n .res 257\n",
        " .zeropage\n .word external\n",
        " .balign 512\n nop\n",
        " .weak entry\nentry: nop\n",
        " .res 65537\n",
        " .word a-b\n",
    ] {
        assert!(object("6502", src).is_err(), "accepted {src}");
    }
    assert!(object("z80", " nop\n").is_err());
    let flat = Assembler::new(
        arch::lookup("6502").unwrap(),
        Options::new().with_format(Format::Binary),
    );
    assert!(o65::build(&flat).is_err());
}
