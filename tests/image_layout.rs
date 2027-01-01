#![cfg(any(feature = "x86", feature = "retro"))]

use rsasm::assembler::{Assembler, Options};
use rsasm::output::{Format, ihex, raw};

fn image(target: &str, options: Options, src: &str) -> Assembler {
    let mut asm = Assembler::new(rsasm::arch::lookup(target).unwrap(), options);
    asm.assemble_str("image.s", src);
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    asm
}

#[cfg(feature = "x86")]
#[test]
fn format_selects_layout_and_writers_check_it() {
    let src = ".byte 1,2\n.data\n.byte 3,4\n";
    for fmt in [Format::Binary, Format::IntelHex] {
        let flat = image("x86-64", Options::new().with_format(fmt), src);
        assert_eq!(raw::build(&flat).unwrap(), [1, 2, 3, 4]);
        assert!(
            ihex::build(&flat)
                .unwrap()
                .starts_with(b":0400000001020304")
        );
        assert!(rsasm::output::elf::build(&flat).is_err());
        assert!(rsasm::output::coff::build(&flat).is_err());
        let obj = image(
            "x86-64",
            Options::new().with_format(fmt).with_format(Format::Elf),
            src,
        );
        assert!(raw::build(&obj).is_err());
        assert!(ihex::build(&obj).is_err());
    }
}

#[cfg(feature = "x86")]
#[test]
fn nonallocated_sections_take_no_image_space() {
    let src = ".long d\n.section .extra,\"\",@progbits\n.space 5\n.data\nd: .byte 0x22\n";
    let asm = image("x86-64", Options::new().with_format(Format::Binary), src);
    assert_eq!(raw::build(&asm).unwrap(), [4, 0, 0, 0, 0x22]);
}

#[cfg(feature = "x86")]
#[test]
fn nasm_alignment_preserves_the_load_origin() {
    let opts = Options::new()
        .with_format(Format::Binary)
        .with_dialect(rsasm::lexer::Dialect::Nasm);
    let asm = image("i8086", opts, "org 0x1001\nalign 16\ntarget: dw target\n");
    let mut expected = vec![0; 15];
    expected.extend([0x10, 0x10]);
    assert_eq!(raw::build(&asm).unwrap(), expected);
    assert!(ihex::build(&asm).unwrap().starts_with(b":10100100"));
}

#[cfg(feature = "x86")]
#[test]
fn section_sizes_and_alignment_must_fit_before_output() {
    for end in [".space 2", ".balign 4"] {
        let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), Options::new());
        let src = format!(".bss\n.space 0x7fffffffffffffff\n.space 0x7fffffffffffffff\n{end}\n");
        asm.assemble_str("overflow.s", &src);
        assert!(!asm.finish());
        assert!(asm.diags.render(&asm.sm, false).contains("size overflow"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn aliases_retain_section_offsets_across_the_address_sign_bit() {
    let asm = image(
        "x86-64",
        Options::new()
            .with_format(Format::Binary)
            .with_base_addr(i64::MAX as u64),
        "start: nop\nnext: nop\n.set alias, start+1\n.quad alias\n",
    );
    for name in ["next", "alias"] {
        let id = asm
            .symbols
            .lookup(asm.interner.lookup(name).unwrap())
            .unwrap();
        let (section, offset) = asm.symbol_target_section(id).unwrap();
        assert_eq!(offset, 1, "{name}");
        assert_eq!(asm.section(section).addr, i64::MAX as u64);
    }
    assert_eq!(&raw::build(&asm).unwrap()[2..], &(1u64 << 63).to_le_bytes());
}

#[cfg(feature = "x86")]
#[test]
fn address_overflow_is_reported() {
    let opts = Options::new().with_format(Format::Binary);
    let mut asm = Assembler::new(
        rsasm::arch::lookup("x86-64").unwrap(),
        opts.clone().with_base_addr(u64::MAX),
    );
    asm.assemble_str("overflow.s", ".byte 1\n");
    assert!(!asm.finish());
    assert!(asm.diags.render(&asm.sm, false).contains("overflow"));
    let asm = image(
        "x86-64",
        opts.with_base_addr(u32::MAX.into()),
        ".byte 1,2\n",
    );
    assert!(ihex::build(&asm).is_err());
    assert!(ihex::encode(u64::MAX, &[1]).is_err());
}

#[cfg(feature = "retro")]
#[test]
fn explicit_origins_set_the_first_address_and_cannot_overlap() {
    let cpu = rsasm::arch::lookup("6502").unwrap();
    let opts = Options::new()
        .with_format(Format::Binary)
        .with_dialect(cpu.default_dialect());
    let text = ".segment \"CODE\"\n.org $1000\n.byte $11,$22\n";
    let asm = image("6502", opts.clone(), text);
    assert_eq!(raw::build(&asm).unwrap(), [0x11, 0x22]);
    assert!(ihex::build(&asm).unwrap().starts_with(b":021000001122"));
    let src = format!("{text}.segment \"DATA\"\n.org $1001\n.byte $aa,$bb\n");
    let asm = image("6502", opts, &src);
    for result in [raw::build(&asm), ihex::build(&asm)] {
        assert!(result.unwrap_err().to_string().contains("overlap"));
    }
}

#[cfg(feature = "x86")]
#[test]
fn flat_bases_follow_relaxation_even_when_their_section_offsets_are_fixed() {
    let src = ".text
entry: jmp end
.space 140
end: .long fixed
.section .ratio,\"a\"
.uleb128 end-entry
.section .fixed,\"a\"
.byte 77
.balign 8,0
fixed: .quad end";
    let asm = image("x86-64", Options::new().with_format(Format::Binary), src);
    let bytes = raw::build(&asm).unwrap();
    // The near jump grows to five bytes. The resulting distance also
    // widens the LEB, so the next aligned section starts at 152.
    assert_eq!(bytes.len(), 168);
    assert_eq!(&bytes[..5], &[0xe9, 140, 0, 0, 0]);
    assert_eq!(&bytes[145..149], &160u32.to_le_bytes());
    assert_eq!(&bytes[149..153], &[0x91, 1, 0, 77]);
    assert_eq!(&bytes[160..], &145u64.to_le_bytes());
}
