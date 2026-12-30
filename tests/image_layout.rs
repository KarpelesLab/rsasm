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
