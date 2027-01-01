//! Narrow address spaces with a 32-bit ELF container.
#![cfg(feature = "retro")]

mod common;
use common::{hex, section};
use rsasm::assembler::{Assembler, Options};
use rsasm::output::elf;

fn assemble(cpu: &str, src: &str) -> Assembler {
    let a = rsasm::arch::lookup(cpu).unwrap();
    let opts = Options::new().with_dialect(a.default_dialect());
    let mut asm = Assembler::new(a, opts);
    asm.assemble_str("module.s", src);
    asm.finish();
    asm
}

fn object(asm: &Assembler) -> Vec<u8> {
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let image = elf::build(asm).unwrap();
    assert_eq!(&image[..5], b"\x7fELF\x01");
    image
}

fn fields(asm: &Assembler) -> Vec<(u64, u32, i64)> {
    asm.relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect()
}

#[test]
fn z80_elf32_uses_explicit_addends_and_a_distinct_index_displacement() {
    let asm = assemble(
        "z80",
        " ld a,ext+1\n ld hl,ext+2\n jr ext\n call ext-4\n ld a,(ix+ext)\n .byte ext\n .word ext\n .long ext\n",
    );
    let b = object(&asm);
    assert!(b.windows(11).any(|s| s == b".rela.text\0"));
    assert_eq!(
        fields(&asm),
        [
            (1, 1, 1),
            (3, 4, 2),
            (6, 3, -1),
            (8, 4, -4),
            (12, 2, 0),
            (13, 1, 0),
            (14, 4, 0),
            (16, 6, 0)
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "3e 00 21 00 00 18 00 cd 00 00 dd 7e 00 00 00 00 00 00 00 00"
    );
}

#[test]
fn z80_gas_packs_lcomm_in_bss_subsection_one() {
    for cpu in ["z80", "z180", "gbz80"] {
        let asm = common::assemble_for(
            cpu,
            ".lcomm a1,2\n.lcomm a2,4\n.bss\nstart: .zero 1\n.text\n.byte a1-start,a2-start",
        );
        object(&asm);
        assert_eq!(section(&asm, ".text"), [1, 3], "{cpu}");
    }
}

#[test]
fn z80_subtypes_and_byte_selectors() {
    for (cpu, flags) in [("z80", 1), ("z180", 2), ("gbz80", 5)] {
        let asm = assemble(
            cpu,
            " ld a,<(ext+1)\n ld b,>(ext+1)\n .byte ^ext\n .word .loword(ext),.hiword(ext)\n",
        );
        let b = object(&asm);
        assert_eq!(&b[18..20], &[220, 0]);
        assert_eq!(&b[36..40], &[flags, 0, 0, 0]);
        assert_eq!(
            fields(&asm),
            [(1, 7, 1), (3, 8, 1), (4, 9, 0), (5, 11, 0), (7, 12, 0)]
        );
    }
    // The restricted high-page addressing mode has no matching ELF relocation.
    assert!(assemble("gbz80", " ldh a,(ext)\n").diags.has_errors());
    for cpu in ["i8080", "i8085", "rcm4k", "6502"] {
        assert!(elf::build(&assemble(cpu, " nop\n")).is_err());
    }
}

#[test]
fn hc_rel_fields_keep_the_pc_bias_in_the_operand() {
    for (cpu, machine, opcode) in [("68hc11", 70, 0xbd), ("68hc12", 53, 0x16)] {
        let asm = assemble(cpu, " jsr ext\n bra ext\n ldx #ext+2\n .word ext-1\n");
        let b = object(&asm);
        assert_eq!(&b[18..20], &[0, machine]);
        assert_eq!(&b[36..40], &[0, 0, 0, 2]);
        assert!(b.windows(10).any(|s| s == b".rel.text\0"));
        assert_eq!(fields(&asm), [(1, 5, 0), (4, 4, -1), (6, 5, 2), (8, 5, -1)]);
        // For a callee at offset 10, ld adds 10-4 to the -1 in the
        // field. The result is 5, counted from the end of BRA at offset 5.
        assert_eq!(
            section(&asm, ".text"),
            [opcode, 0, 0, 0x20, 0xff, 0xce, 0, 2, 0xff, 0xff]
        );
    }
    let asm = assemble("68hc12", " lbne ext\n");
    object(&asm);
    assert_eq!(fields(&asm), [(2, 8, -2)]);
    assert_eq!(section(&asm, ".text"), [0x18, 0x26, 0xff, 0xfe]);
}

#[test]
#[cfg(feature = "x86")]
fn code16_uses_elf32_i386_relocations() {
    let asm = assemble("i8086", "call ext\nmovw $ext, %ax\n");
    let b = object(&asm);
    assert_eq!(&b[18..20], &[3, 0]);
    assert_eq!(fields(&asm), [(1, 21, -2), (4, 20, 0)]);
    assert_eq!(section(&asm, ".text"), [0xe8, 0xfe, 0xff, 0xb8, 0, 0]);
}

#[test]
fn hc_direct_imports_use_byte_relocations() {
    for cpu in ["68hc11", "68hc12"] {
        let asm = assemble(cpu, " DIRECT ext\n ldaa ext+2\n ldaa >ext\n ldaa other\n");
        object(&asm);
        assert_eq!(fields(&asm), [(1, 1, 2), (3, 5, 0), (6, 5, 0)]);
        assert_eq!(hex(&section(&asm, ".text")), "96 02 b6 00 00 b6 00 00");
    }
}
