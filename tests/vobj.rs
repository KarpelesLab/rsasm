//! Check the wire format independently of the vlink round trips in tools/vobj-check.
#![cfg(feature = "retro")]

use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::output::{Format, vobj};

fn assemble(cpu: &str, src: &str) -> Assembler {
    let a = arch::lookup(cpu).unwrap();
    let opts = Options::new()
        .with_dialect(a.default_dialect())
        .with_format(Format::Vobj);
    let mut asm = Assembler::new(a, opts);
    asm.assemble_str("test.s", src);
    asm.finish();
    asm
}

#[track_caller]
fn object(cpu: &str, src: &str) -> Vec<u8> {
    let asm = assemble(cpu, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    vobj::build(&asm).unwrap()
}

#[test]
fn z80_absolute_call_and_relative_jump_to_import() {
    assert_eq!(Format::from_name("vobj"), Some(Format::Vobj));
    let obj = object("z80", ".global begin\nbegin: call ext\n jr ext\n");
    // One section and three symbols. The section itself has index 1.
    let mut expected = b"VOBJ\x02\x08\x02z80\0\x01\x03".to_vec();
    expected.extend(b".text\0\x01\x03\x01\0\0");
    expected.extend(b"begin\0\x01\x08\x01\0\0");
    expected.extend(b"ext\0\x02\0\0\0\0");
    expected.extend(b".text\0acrx\0\0\x01\x05\x02\x05");
    expected.extend([0xcd, 0, 0, 0x18, 0]);
    let minus_one = [0x84, 255, 255, 255, 255];
    expected.extend([1, 1, 0, 16]);
    expected.extend(minus_one);
    expected.extend([0, 3]);
    // PC is the relocated byte, JR counts from the next instruction.
    expected.extend([2, 4, 0, 8]);
    expected.extend(minus_one);
    expected.extend(minus_one);
    expected.push(3);
    assert_eq!(obj, expected);
}

#[test]
fn partial_addresses_keep_the_addend_before_byte_selection() {
    let asm = assemble(
        "65816",
        " lda #<(addr+1)\n ldx #>(addr+1)\n lda #^(addr+1)\n",
    );
    let obj = vobj::build(&asm).unwrap();
    assert!(obj.starts_with(b"VOBJ\x02\x08\x036502\0"));
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.addend, r.kind))
        .collect();
    assert_eq!(relocs, [(1, 1, 0xff), (3, 1, 0xff00), (5, 1, 0xff0000)]);
}

#[test]
fn big_endian_swapped_longword_uses_two_word_relocations() {
    let asm = assemble("jaguar-dsp", " movei #addr,r2\n");
    assert!(
        vobj::build(&asm)
            .unwrap()
            .starts_with(b"VOBJ\x01\x08\x04jagrisc\0")
    );
    let mut relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.desc.size, r.kind))
        .collect();
    relocs.sort();
    assert_eq!(relocs, [(2, 2, 0xffff), (4, 2, 0xffff0000)]);
}

#[test]
fn sunplus_far_address_offsets_are_in_words_and_leave_opcode_alone() {
    let obj = object("unsp11", " call ext+2\n");
    assert!(obj.starts_with(b"VOBJ\x02\x10\x02unsp\0"));
    assert!(obj.ends_with(&[
        0x40, 0xf0, 0, 0, 1, 0, 0, 6, 0x84, 0, 0, 0x3f, 0, 2, 2, 1, 1, 0, 16, 0x84, 255, 255, 0, 0,
        2, 2,
    ]));
    let short = object("unsp", " jmp last+1\nlast: nop\n nop\n");
    assert!(short.ends_with(&[1, 0xee, 0x65, 0xf1, 0x65, 0xf1]));
}

#[test]
fn uninitialized_storage_takes_no_bytes() {
    let obj = object("6809", " .bss\n .space 256\n");
    assert!(obj.ends_with(b".bss\0aurw\0\0\x01\x84\0\x01\0\0\0\0"));
}

#[test]
fn unsupported_fields_and_attributes_do_not_make_broken_objects() {
    for (cpu, source) in [
        ("z80", " .word ext-other\n"),
        ("z80", " .word ext*2\n"),
        ("z80", " .quad ext\n"),
        ("z80", " .arch 6502\n .word ext\n"),
        ("z80", " .hidden foo\nfoo: nop\n"),
        ("pdp11", " br ext\n"),
        ("unsp", " .byte 1\n"),
        ("unsp", " .byte 0\nodd: .byte 0\n"),
        ("unsp", " jne ext\n"),
    ] {
        assert!(
            vobj::build(&assemble(cpu, source)).is_err(),
            "{cpu} accepted {source}"
        );
    }
    let flat = Assembler::new(
        arch::lookup("z80").unwrap(),
        Options::new().with_format(Format::Binary),
    );
    assert!(vobj::build(&flat).is_err());
    #[cfg(feature = "x86")]
    assert!(vobj::build(&assemble("x86_64", " nop\n")).is_err());
}

#[test]
fn cmos_and_commodore_variants_use_the_6502_family_header() {
    for cpu in ["65sc02", "r65c02", "4510"] {
        assert!(object(cpu, " jsr ext\n").starts_with(b"VOBJ\x02\x08\x026502\0"));
    }
}

#[test]
fn motorola_direct_keeps_the_page_offset_in_the_byte_addend() {
    let asm = assemble(
        "6809",
        " setdp $12\n DIRECT ext\n lda ext+1\n sta ext\n ldx >ext\n lda other",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let obj = vobj::build(&asm).unwrap();
    assert!(
        obj.windows(10)
            .any(|w| w == [0x96, 0, 0x97, 0, 0xbe, 0, 0, 0xb6, 0, 0])
    );
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.desc.size, r.addend))
        .collect();
    assert_eq!(
        relocs,
        [(1, 1, -0x11ff), (3, 1, -0x1200), (5, 2, 0), (8, 2, 0)]
    );
}
