//! PE/COFF object output (`-f coff`).
//!
//! The whole-object expectations below are llvm-mc 22's objects for the same
//! source, byte for byte: for these the two assemblers write identical files,
//! down to the order of the symbol and string tables, so the object llvm-mc
//! wrote is what rsasm has to write. `tools/coff-diff` checks many more cases
//! in a canonical form that does not depend on table order.

#![cfg(feature = "x86")]

mod common;

use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::lexer::Dialect;
use rsasm::output::{self, Format};

fn assemble(arch: &str, dialect: Dialect, format: Format, src: &str) -> Assembler {
    let options = Options::new().with_format(format).with_dialect(dialect);
    let mut asm = Assembler::new(arch::lookup(arch).expect("backend"), options);
    asm.assemble_str("in.s", src);
    asm.finish();
    asm
}

fn coff(arch: &str, src: &str) -> Vec<u8> {
    let asm = assemble(arch, Dialect::Gas, Format::Coff, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    output::coff::build(&asm).expect("COFF output")
}

fn errors(arch: &str, format: Format, src: &str) -> String {
    let asm = assemble(arch, Dialect::Gas, format, src);
    assert!(asm.diags.has_errors(), "expected an error:\n{src}");
    asm.diags.render(&asm.sm, false)
}

fn unhex(parts: &[&str]) -> Vec<u8> {
    let s: String = parts.concat();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn u16at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn u32at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

/// Each section header's short name and characteristics.
fn sections(b: &[u8]) -> Vec<(String, u32)> {
    (0..u16at(b, 2) as usize)
        .map(|i| {
            let h = 20 + 40 * i;
            let name = String::from_utf8_lossy(&b[h..h + 8])
                .trim_end_matches('\0')
                .to_string();
            (name, u32at(b, h + 36))
        })
        .collect()
}

#[test]
fn unique_sections_reopen_by_name_and_id_without_becoming_comdat() {
    let b = coff(
        "x86-64",
        concat!(
            ".section .CRT$XCU,\"dr\",unique,0\n.byte 1\n",
            ".section .CRT$XCU,\"dr\",unique,1\n.byte 2\n",
            ".section .CRT$XCU,\"dr\",unique,0\n.byte 3\n",
            ".section .CRT$XCU,\"dr\"\n.byte 4\n",
        ),
    );
    let secs = sections(&b);
    assert_eq!(secs.len(), 6);
    for (i, expected) in [&[1, 3][..], &[2], &[4]].iter().enumerate() {
        let h = 20 + (i + 3) * 40;
        assert_eq!(secs[i + 3], (".CRT$XCU".to_owned(), 0x4010_0040));
        let start = u32at(&b, h + 20) as usize;
        assert_eq!(&b[start..start + u32at(&b, h + 16) as usize], *expected);
    }
    for id in ["-1", "4294967295", "4294967296", "missing"] {
        let src = format!(".section .foo,\"dr\",unique,{id}\n");
        assert!(errors("x86-64", Format::Coff, &src).contains("unique section ID"));
    }
}

/// LLVM's address-significance entries count COFF auxiliary records too.
/// The section's own auxiliary record must describe its final contents.
#[test]
fn coff_address_significance_indexes_symbols_and_private_sections() {
    let b = coff(
        "x86-64",
        concat!(
            ".text\nf: ret\n.Ltmp: nop\n.data\n.Ld: .long 7\ng: .long f\n",
            ".addrsig\n.addrsig_sym f\n.addrsig_sym .Ltmp\n.addrsig_sym .Ld\n",
            ".addrsig_sym f\n.addrsig_sym g\n.addrsig_sym never_used\n",
        ),
    );
    let symtab = u32at(&b, 8) as usize;
    let strtab = symtab + 18 * u32at(&b, 12) as usize;
    let secs = sections(&b);
    let (i, (_, flags)) = secs
        .iter()
        .enumerate()
        .find(|(_, (name, _))| {
            let Some(off) = name.strip_prefix('/') else {
                return false;
            };
            let start = strtab + off.parse::<usize>().unwrap();
            b[start..].starts_with(b".llvm_addrsig\0")
        })
        .expect("address-significance table");
    assert_eq!(
        *flags, 0x0010_0800,
        "one-byte alignment and IMAGE_SCN_LNK_REMOVE"
    );
    let h = 20 + i * 40;
    let start = u32at(&b, h + 20) as usize;
    assert_eq!(u32at(&b, h + 16), 5);
    let entries = &b[start..start + 5];
    for (&index, expected) in entries.iter().zip(["f", ".text", ".data", "f", "g"]) {
        let offset = symtab + 18 * index as usize;
        let name = std::str::from_utf8(&b[offset..offset + 8])
            .unwrap()
            .trim_end_matches('\0');
        assert_eq!(name, expected);
    }
    let aux = symtab + 18 * (i * 2 + 1);
    assert_eq!(u32at(&b, aux), 5, "section length");
    assert_eq!(u32at(&b, aux + 8), 0x82f1_ad03, "JamCRC of the table");
    assert!(errors("x86-64", Format::Coff, ".addrsig_sym\n").contains("symbol name"));
}

#[test]
fn safe_seh_records_final_indices_and_marks_handlers_as_functions() {
    let b = coff(
        "i386",
        concat!(
            ".section .text$foo,\"xr\",discard,_foo\n.globl _foo\n_foo: ret\n",
            ".safeseh _foo\n.weak w\nw: ret\n.safeseh _bar\n_bar: ret\n",
            ".safeseh _foo\n.addrsig\n.addrsig_sym _bar\n",
            ".safeseh _ext\n.set @feat.00,1\n",
        ),
    );
    let h = 20 + 4 * 40;
    let start = u32at(&b, h + 20) as usize;
    assert_eq!(sections(&b)[4], (".sxdata".into(), 0x0030_0200));
    assert_eq!(u32at(&b, h + 16), 12, "one entry per distinct handler");
    assert_eq!(u16at(&b, h + 32), 0, "no relocations");
    let symbols = u32at(&b, 8) as usize;
    // The COMDAT key immediately follows its section and the weak
    // definition takes three slots. The first handler has index 8.
    for (i, (index, name, section)) in [(8, "_foo", 4), (16, "_bar", 4), (17, "_ext", 0)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(u32at(&b, start + i * 4), index);
        let at = symbols + index as usize * 18;
        assert_eq!(&b[at..at + name.len()], name.as_bytes());
        assert_eq!(u16at(&b, at + 12), section);
        assert_eq!(u16at(&b, at + 14), 0x20);
    }
    let feat = symbols + 18 * 18;
    assert_eq!(&b[feat..feat + 8], b"@feat.00");
    assert_eq!(u32at(&b, feat + 8), 1);
    assert_eq!(u16at(&b, feat + 12), 0xffff);
}

#[test]
fn coff_symbol_indices_follow_relaxation_and_retain_private_labels() {
    let b = coff(
        "i386",
        "jmp Lx\n.space 150\n.symidx Lx\nLx: ret\n.safeseh Lx\n",
    );
    let text = u32at(&b, 20 + 20) as usize;
    let sxdata = u32at(&b, 20 + 3 * 40 + 20) as usize;
    assert_eq!(u32at(&b, text + 5 + 150), 8);
    assert_eq!(u32at(&b, sxdata), 8);
    let at = u32at(&b, 8) as usize + 8 * 18;
    assert_eq!(&b[at..at + 2], b"Lx");
    assert_eq!(u32at(&b, at + 8), 159);

    for src in [
        ".symidx 1",
        ".safeseh",
        ".safeseh h+1",
        ".safeseh h,h",
        ".bss\n.symidx h",
    ] {
        errors("i386", Format::Coff, src);
    }
    assert!(errors("x86-64", Format::Coff, ".safeseh h").contains("i386"));
    assert!(errors("i386", Format::Elf, ".safeseh h").contains("COFF"));
    assert!(errors("i386", Format::Elf, ".symidx h").contains("COFF"));
}

#[test]
fn coff_relocation_overflow_counts_the_leading_record() {
    // Check the cutover in a single assembly. Each relocation is 10 bytes.
    let mut src = ".long ext\n".repeat(65_534);
    src.push_str(".data\n");
    src.push_str(&".long ext\n".repeat(65_535));
    src.push_str(".section .rdata,\"dr\"\n");
    src.push_str(&".long ext\n".repeat(65_536));
    let b = coff("i386", &src);
    for (section, count) in [(0, 65_534), (1, 65_535), (3, 65_536)] {
        let h = 20 + section * 40;
        let mut at = u32at(&b, h + 24) as usize;
        let overflow = count >= 65_535;
        assert_eq!(u32at(&b, h + 36) & 0x0100_0000 != 0, overflow);
        assert_eq!(u16at(&b, h + 32) as usize, count.min(65_535));
        let aux = u32at(&b, 8) as usize + 18 * (section * 2 + 1);
        assert_eq!(u16at(&b, aux + 4) as usize, count.min(65_535));
        if overflow {
            assert_eq!(u32at(&b, at) as usize, count + 1);
            assert_eq!(&b[at + 4..at + 10], &[0; 6]);
            at += 10;
        }
        for i in [0, count - 1] {
            assert_eq!(u32at(&b, at + i * 10) as usize, i * 4);
            assert_eq!(u32at(&b, at + i * 10 + 4), 8);
            assert_eq!(u16at(&b, at + i * 10 + 8), 6);
        }
    }
}

#[test]
fn a_hello_world_for_x86_64_matches_llvm_mc() {
    // llvm-mc -triple=x86_64-windows-msvc -filetype=obj
    let src = r#"        .text
        .globl  main
main:
        subq    $40, %rsp
        leaq    msg(%rip), %rcx
        call    puts
        xorl    %eax, %eax
        addq    $40, %rsp
        ret
        .section .rdata,"dr"
msg:    .asciz  "Hello"
"#;
    let expected = unhex(&[
        "6486040000000000e50000000b000000000000002e74657874000000000000000000000017000000b4000000cb000000",
        "0000000002000000200030602e64617461000000000000000000000000000000df000000000000000000000000000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e726461",
        "74610000000000000000000006000000df000000000000000000000000000000400010404883ec28488d0d00000000e8",
        "0000000031c04883c428c3070000000900000004000c0000000a000000040048656c6c6f002e74657874000000000000",
        "000100000003011700000002000000977f1b960100000000002e64617461000000000000000200000003010000000000",
        "000000000000000200000000002e62737300000000000000000300000003010000000000000000000000000300000000",
        "002e72646174610000000000000400000003010600000000000000ab7d81600400000000006d61696e00000000000000",
        "000100000002006d736700000000000000000004000000030070757473000000000000000000000000020004000000",
    ]);
    assert_eq!(coff("x86-64", src), expected);
}

#[test]
fn a_hello_world_for_i386_matches_llvm_mc() {
    // llvm-mc -triple=i686-windows-msvc -filetype=obj
    let src = r#"        .text
        .globl  _main
_main:
        pushl   $msg
        call    _puts
        addl    $4, %esp
        xorl    %eax, %eax
        ret
        .section .rdata,"dr"
msg:    .asciz  "Hello"
"#;
    let expected = unhex(&[
        "4c01040000000000de0000000b000000000000002e74657874000000000000000000000010000000b4000000c4000000",
        "0000000002000000200030602e64617461000000000000000000000000000000d8000000000000000000000000000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e726461",
        "74610000000000000000000006000000d8000000000000000000000000000000400010406800000000e80000000083c4",
        "0431c0c301000000090000000600060000000a000000140048656c6c6f002e7465787400000000000000010000000301",
        "1000000002000000f32449300100000000002e6461746100000000000000020000000301000000000000000000000000",
        "0200000000002e62737300000000000000000300000003010000000000000000000000000300000000002e7264617461",
        "0000000000000400000003010600000000000000ab7d81600400000000005f6d61696e00000000000000010000000200",
        "6d73670000000000000000000400000003005f707574730000000000000000000000020004000000",
    ]);
    assert_eq!(coff("i386", src), expected);
}

#[cfg(feature = "aarch64")]
#[test]
fn a_tail_call_for_arm64_matches_llvm_mc() {
    // llvm-mc -triple=aarch64-windows-msvc -filetype=obj
    let src = r#"        .text
        .globl  main
main:
        adrp    x0, msg
        add     x0, x0, :lo12:msg
        b       puts
        .section .rdata,"dr"
msg:    .asciz  "Hello"
"#;
    let expected = unhex(&[
        "64aa040000000000e40000000b000000000000002e7465787400000000000000000000000c000000b4000000c0000000",
        "0000000003000000200030602e64617461000000000000000000000000000000de000000000000000000000000000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e726461",
        "74610000000000000000000006000000de00000000000000000000000000000040001040000000900000009100000014",
        "0000000009000000040004000000090000000600080000000a000000030048656c6c6f002e7465787400000000000000",
        "0100000003010c00000003000000e398293c0100000000002e6461746100000000000000020000000301000000000000",
        "0000000000000200000000002e6273730000000000000000030000000301000000000000000000000000030000000000",
        "2e72646174610000000000000400000003010600000000000000ab7d81600400000000006d61696e0000000000000000",
        "0100000002006d736700000000000000000004000000030070757473000000000000000000000000020004000000",
    ]);
    assert_eq!(coff("aarch64", src), expected);
}

#[test]
fn unwind_data_for_a_function_matches_llvm_mc() {
    // llvm-mc -triple=x86_64-windows-msvc -filetype=obj
    let src = r#"        .text
        .globl  f
        .def    f; .scl 2; .type 32; .endef
        .seh_proc f
f:
        pushq   %rbp
        .seh_pushreg %rbp
        subq    $32, %rsp
        .seh_stackalloc 32
        .seh_endprologue
        call    g
        addq    $32, %rsp
        popq    %rbp
        ret
        .seh_endproc
"#;
    let expected = unhex(&[
        "6486050000000000280100000c000000000000002e74657874000000000000000000000010000000dc000000ec000000",
        "0000000001000000200030602e64617461000000000000000000000000000000f6000000000000000000000000000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e786461",
        "74610000000000000000000008000000f6000000000000000000000000000000400030402e7064617461000000000000",
        "000000000c000000fe0000000a010000000000000300000040003040554883ec20e8000000004883c4205dc306000000",
        "0b0000000400010502000532015000000000100000000000000000000000000000000300040000000000000003000800",
        "00000600000003002e74657874000000000000000100000003011000000001000000f87ad3200100000000002e646174",
        "61000000000000000200000003010000000000000000000000000200000000002e627373000000000000000003000000",
        "03010000000000000000000000000300000000002e786461746100000000000004000000030108000000000000004b2f",
        "1bb10400000000002e70646174610000000000000500000003010c000000030000002b31bb7c05000000000066000000",
        "000000000000000001002000020067000000000000000000000000000000020004000000",
    ]);
    assert_eq!(coff("x86-64", src), expected);
}

#[test]
fn comdat_weak_rva_and_secrel_match_llvm_mc() {
    // llvm-mc -triple=x86_64-windows-msvc -filetype=obj
    let src = r#"        .section .text$f,"xr",discard,f
        .globl  f
f:      ret
        .weak   w
w:      ret
        .data
        .rva    f
        .secrel32 f
        .quad   w
"#;
    let expected = unhex(&[
        "6486040000000000e40000000c000000000000002e74657874000000000000000000000000000000b400000000000000",
        "0000000000000000200030602e64617461000000000000000000000010000000b4000000c40000000000000003000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e746578",
        "74246600000000000000000002000000e200000000000000000000000000000020101060000000000000000000000000",
        "000000000000000008000000030004000000080000000b0008000000090000000100c3c32e7465787400000000000000",
        "0100000003010000000000000000000000000100000000002e6461746100000000000000020000000301100000000300",
        "0000000000000200000000002e6273730000000000000000030000000301000000000000000000000000030000000000",
        "2e746578742466000000000004000000030102000000000000008717bae2040002000000660000000000000000000000",
        "0400000002007700000000000000000000000000000069010b0000000300000000000000000000000000000000000400",
        "000001000000040000000200160000002e7765616b2e772e64656661756c742e6600",
    ]);
    assert_eq!(coff("x86-64", src), expected);
}

#[test]
fn nasm_sections_take_nasm_characteristics() {
    // From `nasm -f win64` 2.16.03: its COFF writer's flags for each kind of
    // section, alignment included.
    let src = "section .text\nret\nsection .data\ndd 1\nsection .rdata\ndb 1\n\
               section .bss\nresb 4\nsection .other\ndb 2\n\
               section .d8 data align=8\ndq 3\nsection .inf info\ndb 1\n";
    let asm = assemble("x86-64", Dialect::Nasm, Format::Coff, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let b = output::coff::build(&asm).unwrap();
    let got = sections(&b);
    let want = [
        (".text", 0x6050_0020),
        (".data", 0xc030_0040),
        (".rdata", 0x4040_0040),
        (".bss", 0xc030_0080),
        (".other", 0x6050_0020),
        (".d8", 0xc040_0040),
        (".inf", 0x0010_0a00),
    ];
    for (name, flags) in want {
        assert!(
            got.iter().any(|(n, f)| n == name && *f == flags),
            "{name} should have {flags:#x}; got {got:x?}"
        );
    }
}

#[test]
fn coff_directives_need_coff_output() {
    let e = errors("x86-64", Format::Elf, ".rva foo\n");
    assert!(e.contains("-f coff"), "{e}");
}

#[test]
fn a_thread_local_common_block_is_an_elf_directive() {
    // Neither `x86_64-w64-mingw32-as` nor llvm-mc for Darwin knows
    // `.tls_common`; both call it an unknown directive.
    for format in [Format::Coff, Format::MachO] {
        let e = errors("x86-64", format, ".tls_common tc, 8, 8\n");
        assert!(e.contains("unknown directive"), "{e}");
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_windows_tls_relocations_keep_the_shift_and_scaled_addends() {
    let b = coff(
        "aarch64",
        "add x0,x1,:secrel_hi12:sym+8\n\
         add x0,x1,:secrel_lo12:sym+8\n\
         ldr x0,[x1,:secrel_lo12:sym+8]\n\
         str w0,[x1,:secrel_lo12:sym+4]\n\
         ldrb w0,[x1,:secrel_lo12:sym+1]\n\
         ldr q0,[x1,:secrel_lo12:sym+16]\n\
         .section .tls$,\"dw\"\n.globl sym\nsym: .space 32\n",
    );
    assert_eq!(named_section(&b, ".tls$").0, 0xc010_0040);
    let (_, code) = named_section(&b, ".text");
    let relocs = u32at(&b, 20 + 24) as usize;
    assert_eq!(u16at(&b, 20 + 32), 6);
    let sym = u32at(&b, relocs + 4);
    let name = u32at(&b, 8) as usize + 18 * sym as usize;
    assert_eq!(&b[name..name + 4], b"sym\0");
    // PE/COFF ARM64 table. 10 = HIGH12A, 9 = LOW12A, 11 = LOW12L.
    // Each memory offset advances by one unit of its own access size.
    for (i, (word, kind)) in [
        (0x9140_2020, 10),
        (0x9100_2020, 9),
        (0xf940_0420, 11),
        (0xb900_0420, 11),
        (0x3940_0420, 11),
        (0x3dc0_0420, 11),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(u32at(&code, 4 * i), word);
        assert_eq!(u32at(&b, relocs + 10 * i), 4 * i as u32);
        assert_eq!(u32at(&b, relocs + 10 * i + 4), sym);
        assert_eq!(u16at(&b, relocs + 10 * i + 8), kind);
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_section_offsets_need_coff_and_a_compatible_field() {
    for format in [Format::Elf, Format::MachO, Format::Binary] {
        for src in ["add x0,x1,:secrel_hi12:sym", "ldr w0,[x1,:secrel_lo12:sym]"] {
            assert!(errors("aarch64", format, src).contains("COFF"));
        }
    }
    for src in [
        "add x0,x1,:secrel_hi12:sym,lsl #12",
        "add x0,x1,:secrel_lo12:sym,lsl #0",
        "add x0,x1,:secrel_lo12:sym@IMGREL",
        "sub x0,x1,:secrel_lo12:sym",
        "adrp x0,:secrel_hi12:sym",
        "ldr x0,[x1,:secrel_hi12:sym]",
        "ldur x0,[x1,:secrel_lo12:sym]",
    ] {
        errors("aarch64", Format::Coff, src);
    }
    for src in [
        "ldr x0,[x1,:secrel_lo12:sym+4]",
        "str q0,[x1,:secrel_lo12:sym-8]",
        "ldr w0,[x1,:lo12:sym+2]",
    ] {
        assert!(errors("aarch64", Format::Coff, src).contains("aligned"));
    }
}

#[cfg(feature = "aarch64")]
#[test]
fn aarch64_thread_local_operators_are_elf_relocations() {
    // llvm-mc refuses each of these for `aarch64-windows-msvc` ("relocation
    // specifier ... unsupported on COFF targets") and for `arm64-apple-macos`
    // ("unknown AArch64 fixup kind"), `.tlsdesccall` included.
    for src in [
        "add x0, x0, :tprel_lo12:v\n",
        "movz x0, :tprel_g1:v\n",
        "adrp x0, :gottprel:v\n",
        "ldr x0, [x0, :gottprel_lo12:v]\n",
        "adrp x0, :tlsdesc:v\n",
        "add x0, x0, :dtprel_lo12:v\n",
        ".tlsdesccall v\nblr x1\n",
    ] {
        for format in [Format::Coff, Format::MachO] {
            let e = errors("aarch64", format, src);
            assert!(e.contains("thread-local access models"), "{src}{e}");
        }
    }
}

#[test]
fn coff_relocation_modifiers_match_their_fields_before_local_folding() {
    for src in [
        ".byte symbol@IMGREL\n.byte 1,2,3",
        ".short symbol@SECREL32",
        ".quad symbol@IMGREL",
        ".long symbol@SECIDX",
        ".secidx symbol+4",
        ".rva symbol@SECREL32",
        ".secrel32 symbol@IMGREL",
        ".secidx symbol@IMGREL",
        ".long symbol@SECREL32-.",
        "symbol: nop\n.long symbol@SECREL32-.",
        ".set symbol, 1\n.byte symbol@IMGREL",
        ".set symbol, 1\n.long symbol@IMGREL",
        "leaq symbol@IMGREL(%rip),%rax",
        "symbol: nop\nleaq symbol@SECREL32(%rip),%rax",
        "movabsq $symbol@SECREL32,%rax",
    ] {
        let message = errors("x86-64", Format::Coff, src);
        assert!(message.contains("COFF"), "{src}\n{message}");
    }
    // These correctly sized declarations can refer to private labels.
    // A label's section offset must not be added to the section index.
    let b = coff(
        "x86-64",
        ".secidx .Ldata\n.secrel32 .Ldata\n.data\n.long 0\n.Ldata: .byte 1\n",
    );
    assert_eq!(named_section(&b, ".text").1, [0, 0, 4, 0, 0, 0]);
    #[cfg(feature = "aarch64")]
    assert!(errors("aarch64", Format::Coff, "add x0,x1,:lo12:var@IMGREL").contains("COFF"));
}

#[test]
fn a_field_coff_has_no_relocation_for_is_refused() {
    // A one-byte PC-relative field, which llvm-mc refuses too.
    let e = errors("x86-64", Format::Coff, "jecxz foo\n");
    assert!(e.contains("no relocation"), "{e}");
}

/// A section's characteristics and bytes, by its full name: a DWARF section
/// is named past eight characters, so its header holds `/<offset>` into the
/// string table instead.
fn named_section(b: &[u8], want: &str) -> (u32, Vec<u8>) {
    let strings = u32at(b, 8) as usize + 18 * u32at(b, 12) as usize;
    for i in 0..u16at(b, 2) as usize {
        let h = 20 + 40 * i;
        let short = String::from_utf8_lossy(&b[h..h + 8])
            .trim_end_matches('\0')
            .to_string();
        let name = match short.strip_prefix('/') {
            Some(n) => {
                let at = strings + n.parse::<usize>().expect("string table offset");
                let end = at + b[at..].iter().position(|&c| c == 0).expect("terminator");
                String::from_utf8_lossy(&b[at..end]).to_string()
            }
            None => short,
        };
        if name == want {
            let (size, at) = (u32at(b, h + 16) as usize, u32at(b, h + 20) as usize);
            return (u32at(b, h + 36), b[at..at + size].to_vec());
        }
    }
    panic!("no `{want}` section");
}

#[test]
fn a_frame_table_in_a_coff_object_is_what_the_mingw_assembler_writes() {
    // x86_64-w64-mingw32-as, for `.cfi_startproc; ret; .cfi_endproc`. The
    // CIE names return address column 32, which is what GNU as numbers it in
    // a PE object, and the FDE's address field holds four, which is what
    // `IMAGE_REL_AMD64_REL32` measures past.
    let (flags, bytes) = named_section(
        &coff("x86-64", ".cfi_startproc\nret\n.cfi_endproc\n"),
        ".eh_frame",
    );
    // IMAGE_SCN_CNT_INITIALIZED_DATA | MEM_READ, aligned to eight bytes.
    assert_eq!(flags, 0x4040_0040);
    assert_eq!(
        bytes,
        unhex(&[
            "1400000000000000017a520001782001",
            "1b0c0708a0010000",
            "140000001c00000004000000010000000000000000000000",
        ])
    );
}

#[test]
fn a_line_table_in_a_coff_object_is_discardable_and_section_relative() {
    let object = coff("x86-64", ".file 1 \"a.c\"\n.loc 1 7\nnop\n");
    // IMAGE_SCN_CNT_INITIALIZED_DATA | MEM_DISCARDABLE | MEM_READ, aligned
    // to one byte: what the mingw assembler gives every `.debug_*` section.
    for name in [".debug_line", ".debug_info", ".debug_abbrev", ".debug_str"] {
        assert_eq!(named_section(&object, name).0, 0x4210_0040, "{name}");
    }
    // `.debug_aranges` is the one it aligns to twice the pointer size.
    assert_eq!(named_section(&object, ".debug_aranges").0, 0x4250_0040);
}

/// The unwind data of a function in a COMDAT section is a COMDAT of its own,
/// associated with the section the function is in so that the linker keeps or
/// drops the two together.
#[test]
fn unwind_data_in_a_comdat_section_matches_llvm_mc() {
    // llvm-mc -triple=x86_64-windows-msvc -filetype=obj
    let src = r#"        .section .text$f,"xr",discard,f
        .globl  f
        .def    f; .scl 2; .type 32; .endef
        .seh_proc f
f:      pushq   %rbp
        .seh_pushreg %rbp
        .seh_endprologue
        popq    %rbp
        ret
        .seh_endproc
"#;
    let expected = unhex(&[
        "6486060000000000390100000d000000000000002e746578740000000000000000000000000000000401000000000000",
        "0000000000000000200030602e6461746100000000000000000000000000000004010000000000000000000000000000",
        "400030c02e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e746578",
        "7424660000000000000000000300000004010000000000000000000000000000201010602e7864617461000000000000",
        "000000000800000007010000000000000000000000000000401030402e7064617461000000000000000000000c000000",
        "0f0100001b010000000000000300000040103040555dc301010100015000000000000003000000000000000000000006",
        "000000030004000000060000000300080000000900000003002e74657874000000000000000100000003010000000000",
        "000000000000000100000000002e64617461000000000000000200000003010000000000000000000000000200000000",
        "002e62737300000000000000000300000003010000000000000000000000000300000000002e74657874246600000000",
        "000400000003010300000000000000485c0f670400020000006600000000000000000000000400200002002e78646174",
        "6100000000000005000000030108000000000000005a9181750400050000002e70646174610000000000000600000003",
        "010c00000003000000e3078f8e04000500000004000000",
    ]);
    assert_eq!(coff("x86-64", src), expected);
}

#[test]
fn common_alignment_is_a_power_of_two_up_to_32_bytes() {
    // llvm-mc stops at 2^5 in a Windows object.
    let e = errors("x86-64", Format::Coff, ".comm big, 8, 6\n");
    assert!(e.contains("32 bytes"), "{e}");
}

#[cfg(feature = "aarch64")]
#[test]
fn x86_64_unwind_directives_are_refused_for_arm64() {
    let e = errors(
        "aarch64",
        Format::Coff,
        ".seh_proc f\nf: ret\n.seh_pushreg rbp\n.seh_endproc\n",
    );
    assert!(e.contains("not an ARM64 unwind directive"), "{e}");
}

/// CodeView line and file information: the `.debug$S` subsection stream, the
/// `SECREL32`/`SECTION` pair naming the function it describes, and the
/// four-byte alignment the string table gives the section.
#[test]
fn codeview_line_table_matches_llvm_mc() {
    // llvm-mc -triple=x86_64-windows-msvc -filetype=obj
    let src = r#"        .cv_file 1 "a.c" "00112233445566778899aabbccddeeff" 1
        .cv_func_id 0
        .text
        .globl  main
        .def    main; .scl 2; .type 32; .endef
main:
        .cv_loc 0 1 3 1
        nop
        .cv_loc 0 1 4 5
        ret
.Lmain_end:
        .section .debug$S,"dr"
        .long   4
        .cv_linetable 0, main, .Lmain_end
        .cv_filechecksums
        .cv_stringtable
"#;
    let expected = unhex(&[
        "64860400000000003601000009000000000000002e74657874000000000000000000000002000000b4000000000000000000",
        "000000000000200030602e64617461000000000000000000000000000000b6000000000000000000000000000000400030c0",
        "2e6273730000000000000000000000000000000000000000000000000000000000000000800030c02e646562756724530000",
        "0000000000006c000000b60000002201000000000000020000004000304290c304000000f200000030000000000000000000",
        "010002000000000000000200000024000000000000000300000001000000040000000100000005000000f400000018000000",
        "01000000100100112233445566778899aabbccddeeff0000f30000000800000000612e63000000000c000000080000000b00",
        "10000000080000000a002e7465787400000000000000010000000301020000000000000010192c730100000000002e646174",
        "61000000000000000200000003010000000000000000000000000200000000002e6273730000000000000000030000000301",
        "0000000000000000000000000300000000002e64656275672453000000000400000003016c00000002000000f211c4e00400",
        "000000006d61696e000000000000000001002000020004000000",
    ]);
    assert_eq!(coff("x86-64", src), expected);
}

/// What llvm-mc refuses in a `.cv_*` directive, refused here too. The last
/// two it answers with a complaint about a label it never named, and with a
/// crash, so there is no wording to follow there; what matters is that
/// neither assembler writes a number it cannot stand behind.
#[test]
fn codeview_refusals_follow_llvm_mc() {
    let cases: &[(&str, &str)] = &[
        (".cv_loc 0 1 1 1\n", "unassigned file number"),
        (
            ".cv_file 2 \"b.c\"\n.cv_func_id 0\n.cv_loc 0 1 1 1\n",
            "unassigned file number",
        ),
        (".cv_file 1 \"a.c\"\n.cv_loc 0 1 1 1\n", "not introduced"),
        (".cv_file 0 \"a.c\"\n", "file number less than one"),
        (
            ".cv_file 1 \"a.c\"\n.cv_file 1 \"a.c\"\n",
            "already allocated",
        ),
        (".cv_func_id 0\n.cv_func_id 0\n", "already allocated"),
        (".cv_func_id 4294967295\n", "[0, UINT_MAX)"),
        (
            ".cv_file 1 \"a.c\"\n.cv_func_id 0\n.cv_loc 0 1 1 1 is_stmt 2\n",
            "is_stmt value not 0 or 1",
        ),
        (
            ".cv_file 1 \"a.c\"\n.cv_func_id 0\nf:\n.cv_loc 0 1 1 0\n\
             .section .other,\"xr\"\n.cv_loc 0 1 2 0\n",
            "same section",
        ),
        (
            ".cv_file 1 \"a.c\"\n.cv_filechecksumoffset 1\n",
            "needs a `.cv_filechecksums`",
        ),
        (
            ".cv_file 1 \"a.c\"\n.cv_file 3 \"b.c\"\n.cv_filechecksums\n",
            "2 is missing",
        ),
    ];
    for (src, want) in cases {
        let e = errors("x86-64", Format::Coff, src);
        assert!(e.contains(want), "{src}\n{e}");
    }
}

#[test]
fn codeview_fpo_is_specific_to_i386() {
    let e = errors("x86-64", Format::Coff, ".cv_fpo_proc f 8\n");
    assert!(e.contains("i386 frame"), "{e}");
}

#[test]
fn codeview_directives_need_a_coff_object() {
    let e = errors("x86-64", Format::Elf, ".cv_file 1 \"a.c\"\n");
    assert!(e.contains("-f coff"), "{e}");
}

#[test]
fn large_section_numbers_in_symbols_comdats_and_weak_aliases() {
    use rsasm::section::SectionKind;

    // The last standard COFF count, the first BigObj count and a number
    // high enough to exercise the upper half in an associative COMDAT.
    for count in [0xfeff, 0xff00, 0x10003] {
        let opts = Options::new().with_format(Format::Coff);
        let mut asm = Assembler::new(arch::lookup("x86-64").unwrap(), opts);
        // The writer adds .text, .data and .bss before these sections.
        for i in 0..count - 5 {
            let name = asm.interner.intern(&format!(".d{i}"));
            asm.get_or_create_section(name, SectionKind::Progbits, Default::default(), 1);
        }
        asm.assemble_str(
            "big.s",
            ".text\ncall leaf\n\
             .section .text$leaf,\"xr\",discard,leaf\n.globl leaf\nleaf: ret\n\
             .section .rdata$leaf,\"dr\",associative,leaf\n.symidx leaf\n\
             .weak extra\nextra: .byte 9\n",
        );
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        let b = output::coff::build(&asm).unwrap();
        let (header, table, size) = if count == 0xfeff {
            assert_eq!(u16at(&b, 2) as usize, count);
            (20, u32at(&b, 8) as usize, 18)
        } else {
            assert_eq!(u32at(&b, 44) as usize, count);
            (56, u32at(&b, 48) as usize, 20)
        };
        let section = |symbol| {
            let off = table + symbol * size + 12;
            if size == 18 {
                u16at(&b, off) as usize
            } else {
                u32at(&b, off) as usize
            }
        };
        let call = u32at(&b, header + 24) as usize;
        let leaf = u32at(&b, call + 4) as usize;
        assert_eq!(section(leaf), count - 1);
        assert_eq!(section(leaf + 1), count);
        let aux = table + (leaf + 2) * size;
        assert_eq!(b[aux + 14], 5); // IMAGE_COMDAT_SELECT_ASSOCIATIVE
        let parent = u16at(&b, aux + 12) as usize | ((u16at(&b, aux + 16) as usize) << 16);
        assert_eq!(parent, count - 1);
        let data = u32at(&b, header + 40 * (count - 1) + 20) as usize;
        assert_eq!(u32at(&b, data) as usize, leaf);
        let alias = u32at(&b, table + (leaf + 4) * size) as usize;
        assert_eq!(alias, leaf + 5);
        assert_eq!(section(alias), count);
    }
}

#[test]
fn file_name_fits_the_auxiliary_record_count() {
    for (force, size, at) in [(false, 18, 8), (true, 20, 48)] {
        let build = |name: &str| {
            let opts = Options::new()
                .with_format(Format::Coff)
                .with_coff_bigobj(force);
            let mut asm = Assembler::new(arch::lookup("i386").unwrap(), opts);
            asm.assemble_str("file.s", &format!(".file \"{name}\"\n"));
            assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
            output::coff::build(&asm)
        };
        let name = "a".repeat(255 * size);
        let b = build(&name).unwrap();
        assert_eq!(u32at(&b, at + 4), 6 + 1 + 255);
        let file = u32at(&b, at) as usize + 6 * size;
        assert_eq!(b[file + size - 1], 255);
        assert_eq!(&b[file + size..file + size + name.len()], name.as_bytes());
        let err = build(&format!("{name}b")).unwrap_err().to_string();
        assert!(err.contains("too many auxiliary records"), "{err}");
    }
}

#[test]
fn bss_size_is_a_32_bit_length_without_file_bytes() {
    let b = coff("x86-64", ".bss\n.space 4294967295\n");
    let header = 20 + 2 * 40;
    assert_eq!(u32at(&b, header + 16), u32::MAX);
    assert_eq!(u32at(&b, header + 20), 0);
    let symbols = u32at(&b, 8) as usize;
    assert_eq!(symbols, 20 + 3 * 40);
    assert_eq!(u32at(&b, symbols + 5 * 18), u32::MAX);
    assert_eq!(u32at(&b, symbols + 5 * 18 + 8), 0);
    let asm = assemble(
        "x86-64",
        Dialect::Gas,
        Format::Coff,
        ".bss\n.space 4294967296\n",
    );
    let err = output::coff::build(&asm).unwrap_err().to_string();
    assert!(err.contains("size of COFF section"), "{err}");
}

#[test]
fn quoted_coff_symbols_preserve_names_modifiers_and_reference_order() {
    let src = r#"
.def "@feat.00"
.scl 3
.type 0
.endef
.globl "@feat.00"
"@feat.00" = 1
.globl "?fun@@YAHXZ"
"?fun@@YAHXZ":
.long "?other@@YAHXZ"@IMGREL
.long "sym@IMGREL"
.long "?fun@@YAHXZ"
.data
.asciz "sym@IMGREL"
later:
.symidx "?other@@YAHXZ"
.symidx later
"#;
    for (arch, abs, rva) in [("x86-64", 2, 3), ("i386", 6, 7)] {
        let b = coff(arch, src);
        let rel = u32at(&b, 20 + 24) as usize;
        for (i, (index, kind)) in [(8, rva), (9, abs), (7, abs)].iter().enumerate() {
            assert_eq!(u32at(&b, rel + 10 * i + 4), *index);
            assert_eq!(u16at(&b, rel + 10 * i + 8), *kind);
        }
        let data = u32at(&b, 60 + 20) as usize;
        assert_eq!(&b[data..data + 11], b"sym@IMGREL\0");
        assert_eq!(u32at(&b, data + 11), 8);
        assert_eq!(u32at(&b, data + 15), 10);
        let syms = u32at(&b, 8) as usize;
        assert_eq!(&b[syms + 108..syms + 116], b"@feat.00");
        assert_eq!(u32at(&b, syms + 116), 1);
        assert!(b.ends_with(b"?other@@YAHXZ\0?fun@@YAHXZ\0sym@IMGREL\0"));
    }
    for src in [r#".globl """#, r#".long "x\0y""#, r#""\xff":"#] {
        assert!(errors("x86-64", Format::Coff, src).contains("symbol name"));
    }
}

#[test]
fn long_coff_names_share_string_table_suffixes() {
    let b = coff("x86-64", "long_suffix:\nlong_long_suffix:\n");
    let syms = u32at(&b, 8) as usize;
    let strings = syms + 18 * u32at(&b, 12) as usize;
    assert_eq!(&b[strings + 4..], b"long_long_suffix\0");
    assert_eq!(u32at(&b, syms + 6 * 18 + 4), 9);
    assert_eq!(u32at(&b, syms + 7 * 18 + 4), 4);
}

#[test]
fn coff_suffix_keys_preserve_section_offsets_and_nasm_order() {
    // All names tie on the final eight bytes. The section header and
    // symbol must still point at the correct suffix of the longest name.
    let b = coff(
        "x86-64",
        ".section .same_tail,\"dr\"\na.same_tail:\nb.same_tail:\n",
    );
    let syms = u32at(&b, 8) as usize;
    let strings = syms + 18 * u32at(&b, 12) as usize;
    assert_eq!(&b[strings + 4..], b"b.same_tail\0a.same_tail\0");
    assert_eq!(&b[20 + 3 * 40..][..8], b"/17\0\0\0\0\0");
    assert_eq!(u32at(&b, syms + 6 * 18 + 4), 17);
    assert_eq!(u32at(&b, syms + 8 * 18 + 4), 16);
    assert_eq!(u32at(&b, syms + 9 * 18 + 4), 4);

    let asm = assemble(
        "x86-64",
        Dialect::Nasm,
        Format::Coff,
        "long_suffix: db 1\nlong_long_suffix: db 2\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let b = output::coff::build(&asm).unwrap();
    let strings = u32at(&b, 8) as usize + 18 * u32at(&b, 12) as usize;
    assert_eq!(&b[strings + 4..], b"long_suffix\0long_long_suffix\0");
}

/// Use the same input as the differential tests, and check the ABI fields
/// directly so this suite also runs on hosts without LLVM.
fn codeview_case(arch: &str, name: &str) -> Vec<u8> {
    let corpus = match arch {
        "i386" => include_str!("../tools/coff-diff/i386-codeview.txt"),
        "x86-64" => include_str!("../tools/coff-diff/x86-64-codeview.txt"),
        _ => unreachable!(),
    };
    coff(arch, common::corpus_case(corpus, name))
}

fn codeview_stream(obj: &[u8]) -> (&[u8], &[[u8; 10]]) {
    let h = obj[20..]
        .as_chunks::<40>()
        .0
        .iter()
        .take(u16at(obj, 2) as usize)
        .find(|h| h.starts_with(b".debug$S"))
        .unwrap();
    let data = u32at(h, 20) as usize;
    let rel = u32at(h, 24) as usize;
    (
        &obj[data..data + u32at(h, 16) as usize],
        &obj[rel..].as_chunks::<10>().0[..u16at(h, 32) as usize],
    )
}

#[test]
fn codeview_variable_locations_include_gaps_registers_and_offsets() {
    let b = codeview_case("x86-64", "variable locations with a gap");
    let (s, relocs) = codeview_stream(&b);
    assert_eq!(u32at(s, 8), 76); // length of the Symbols subsection
    assert_eq!(s.len(), 88);
    assert_eq!(u16at(s, 12), 18);
    assert_eq!(u16at(s, 14), 0x1141);
    assert_eq!(u16at(s, 16), 17);
    assert_eq!(u32at(s, 20), 2); // range starts at .text+2
    assert_eq!(u16at(s, 26), 12);
    assert_eq!(u16at(s, 28), 3); // gap start relative to the range
    assert_eq!(u16at(s, 30), 4); // gap length
    assert_eq!(u16at(s, 34), 0x1142);
    assert_eq!(u32at(s, 36) as i32, -8);
    assert_eq!(u16at(s, 50), 0x1143);
    assert_eq!(u16at(s, 52), 18);
    assert_eq!(u32at(s, 56), 12);
    assert_eq!(u16at(s, 70), 0x1145);
    assert_eq!(u16at(s, 72), 335);
    assert_eq!(u16at(s, 74), 0x21);
    assert_eq!(u32at(s, 76) as i32, -16);
    assert_eq!(relocs.len(), 8);
    for (pair, at) in relocs.as_chunks::<2>().0.iter().zip([20, 40, 60, 80]) {
        assert_eq!(u32at(&pair[0], 0), at);
        assert_eq!(u16at(&pair[0], 8), 11); // SECREL
        assert_eq!(u32at(&pair[1], 0), at + 4);
        assert_eq!(u16at(&pair[1], 8), 10); // SECTION
    }

    let b = codeview_case("x86-64", "variable locations after branch relaxation");
    let (s, _) = codeview_stream(&b);
    assert_eq!(u16at(s, 14), 156);
    assert_eq!(u16at(s, 16), 155);
    assert_eq!(u16at(s, 18), 0);
}

#[test]
fn codeview_long_locations_split_at_the_maximum_range() {
    let b = coff(
        "x86-64",
        concat!(
            ".byte 0\n.Lstart: .space 61441\n.Lend: .space 65536\n.Lnext: nop\n.Lfinish:\n",
            ".section .debug$S,\"dr\"\n.cv_def_range .Lstart .Lend .Lnext .Lfinish, reg, 17\n",
        ),
    );
    let (s, relocs) = codeview_stream(&b);
    assert_eq!(s.len(), 48);
    assert_eq!(relocs.len(), 6);
    for (row, (start, len)) in
        s.as_chunks::<16>()
            .0
            .iter()
            .zip([(1, 61440), (61441, 1), (126978, 1)])
    {
        assert_eq!(u32at(row, 8), start);
        assert_eq!(u16at(row, 14), len);
    }
}

#[test]
fn codeview_rejects_invalid_locations_and_ranges() {
    for (args, want) in [
        ("a b, unknown, 0", "unknown location"),
        ("a b, reg, -1", "register number out of range"),
        ("a b, reg, 65536", "register number out of range"),
        ("a b, reg_rel, 81, 0", "comma before base pointer"),
        (
            "a b, frame_ptr_rel, 2147483648",
            "frame pointer offset out of range",
        ),
        ("a b, subfield_reg, 17, -1", "offset in parent out of range"),
        ("a b, reg, other", "absolute value"),
        ("b a, reg, 0", "ordered labels"),
        ("a c b c, reg, 0", "non-overlapping"),
        ("a data, reg, 0", "same section"),
        ("a missing, reg, 0", "defined label"),
    ] {
        let src = format!("a: nop\nb: ret\nc:\n.data\ndata:\n.cv_def_range {args}\n");
        let msg = errors("x86-64", Format::Coff, &src);
        assert!(msg.contains(want), "{src}\n{msg}");
    }
}

#[test]
fn inline_sites_project_nested_calls_into_their_callers() {
    let b = codeview_case("x86-64", "nested inline sites with file changes and gaps");
    let (s, reloc) = codeview_stream(&b);
    assert_eq!(u32at(s, 8), 64);
    assert_eq!(u16at(s, 12), 30);
    // In the first site, count the nested call once. Change files using
    // checksum table offsets 32 and 24. Close and reopen across the gap.
    assert_eq!(
        &s[28..44],
        &[
            11, 1, 11, 0x21, 5, 32, 11, 0x45, 4, 2, 5, 24, 11, 0x31, 4, 2,
        ]
    );
    assert_eq!(u16at(s, 44), 22);
    // The nested site starts two bytes in and steps back one source line.
    assert_eq!(&s[60..68], &[11, 2, 11, 0x32, 4, 3, 0, 0]);

    let table = &s[76..];
    assert_eq!(u32at(table, 0), 0xf2);
    assert_eq!(u32at(table, 16), 13);
    assert_eq!(u32at(table, 24), 5);
    for (i, (addr, line, col)) in [
        (0, 0x8000_0007, 1),
        (1, 8, 3),
        (9, 9, 0),
        (10, 8, 3),
        (12, 10, 0),
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(u32at(table, 32 + i * 8), *addr);
        assert_eq!(u32at(table, 36 + i * 8), *line);
        assert_eq!(u16at(table, 72 + i * 4), *col);
    }
    assert_eq!(reloc.len(), 2);
    assert_eq!(u32at(&reloc[0], 0), 84);
    assert_eq!(u32at(&reloc[1], 0), 88);
}

#[test]
fn inline_annotations_compress_operands_after_layout() {
    let b = codeview_case(
        "x86-64",
        "inline annotations with forward labels and no caller rows",
    );
    let (s, _) = codeview_stream(&b);
    assert_eq!(&s[..9], &[6, 0x80, 0x80, 3, 20, 11, 0x51, 4, 1]);

    let b = coff(
        "x86-64",
        concat!(
            ".cv_file 1 \"a.c\"\n.cv_func_id 0\n.cv_inline_site_id 1 within 0 inlined_at 1 3\n",
            "f: jmp end\n.space 128\n.cv_loc 1 1 8193 0\n.space 16384\nend:\n",
            ".section .debug$S,\"dr\"\n.cv_inline_linetable 1 1 1 f end\n",
        ),
    );
    let (s, _) = codeview_stream(&b);
    // Line +8192, code +133 (the jump grew to five bytes), length 16384.
    assert_eq!(
        s,
        &[6, 0xc0, 0, 0x40, 0, 3, 0x80, 0x85, 4, 0xc0, 0, 0x40, 0]
    );
}

#[test]
fn inline_records_check_parents_files_and_function_bounds() {
    let prefix = ".cv_file 1 \"a\"\n.cv_file 2 \"b\"\n.cv_func_id 0\n";
    let site = ".cv_inline_site_id 1 within 0 inlined_at 1 8 3\n";
    for (src, want) in [
        (
            ".cv_inline_site_id 1 within 1 inlined_at 1 7",
            "parent function id",
        ),
        (
            ".cv_inline_site_id 0 within 0 inlined_at 1 7",
            "already allocated",
        ),
        (
            ".cv_inline_site_id 1 within 0 inlined_at 4 7",
            "unassigned file",
        ),
        (".cv_inline_site_id 1 within 0 inlined_at 1", "line number"),
        (".cv_inline_site_id 1 0 1 7", "within"),
        (".cv_inline_site_id 1 within 0 at 1 7", "inlined_at"),
    ] {
        let msg = errors("x86-64", Format::Coff, &format!("{prefix}{src}\n"));
        assert!(msg.contains(want), "{src}\n{msg}");
    }
    for (src, want) in [
        (
            "f: nop\ne:\n.cv_inline_linetable 1 4 7 f e",
            "unassigned file",
        ),
        (
            "f: nop\ne:\n.cv_inline_linetable 2 1 7 f e",
            "not introduced",
        ),
        (
            ".cv_loc 1 1 7\nnop\nf: ret\ne:\n.cv_inline_linetable 1 1 7 f e",
            "outside",
        ),
        (
            "f: .cv_loc 1 2 7\nret\ne:\n.cv_inline_linetable 1 1 7 f e",
            "cv_filechecksums",
        ),
        (
            "f: .cv_loc 1 1 400000000\nret\ne:\n.cv_inline_linetable 1 1 7 f e",
            "29 bits",
        ),
        (".cv_loc 1 1 7\n.data\n.cv_loc 0 1 8", "same section"),
    ] {
        let msg = errors("x86-64", Format::Coff, &format!("{prefix}{site}{src}\n"));
        assert!(msg.contains(want), "{src}\n{msg}");
    }
}

#[test]
fn i386_frame_data_tracks_stack_allocations_and_saved_registers() {
    let b = codeview_case("i386", "frame pointer omission with stack allocations");
    let (s, rel) = codeview_stream(&b);
    assert_eq!(u32at(s, 4), 0xf5);
    assert_eq!(u32at(s, 8), 4 + 4 * 32);
    assert_eq!(rel.len(), 1);
    assert_eq!(u32at(&rel[0], 0), 12);
    assert_eq!(u16at(&rel[0], 8), 7); // DIR32NB against .text
    assert_eq!(u32at(s, 12), 1); // Lfoo at .text+1
    for (i, (start, locals, saved, recipe)) in
        [(0, 0, 0, 1), (3, 12, 0, 1), (4, 12, 4, 46), (7, 44, 4, 46)]
            .iter()
            .enumerate()
    {
        let row = &s[16 + i * 32..];
        assert_eq!(u32at(row, 0), *start);
        assert_eq!(u32at(row, 4), 9 - start);
        assert_eq!(u32at(row, 8), *locals);
        assert_eq!(u32at(row, 12), 12);
        assert_eq!(u32at(row, 16), 0);
        assert_eq!(u32at(row, 20), *recipe);
        assert_eq!(u16at(row, 24), 7 - *start as u16);
        assert_eq!(u16at(row, 26), *saved);
        assert_eq!(u32at(row, 28), if i == 0 { 4 } else { 0 });
    }
    assert_eq!(u32at(s, 144), 0xf3);
    assert!(
        s[152 + 46..]
            .starts_with(b"$T0 .raSearch = $eip $T0 ^ = $esp $T0 4 + = $ebx $T0 16 - ^ = \0")
    );
}

#[test]
fn i386_frame_programs_handle_realignment_and_share_strings() {
    let b = codeview_case("i386", "aligned stack under a frame pointer");
    let (s, _) = codeview_stream(&b);
    // Stack allocation after setting EBP leaves the final program valid.
    assert_eq!(u32at(s, 8), 4 + 5 * 32);
    let last = &s[16 + 4 * 32..];
    assert_eq!(u32at(last, 0), 7);
    assert_eq!(u16at(last, 24), 3);
    assert_eq!(u16at(last, 26), 8);
    let offset = u32at(last, 20) as usize;
    assert!(
        s[16 + 5 * 32 + 8 + offset..].starts_with(
            concat!(
                "$T1 $ebp 4 + = $T0 $T1 8 - 16 @ = $eip $T1 ^ = $esp $T1 4 + = ",
                "$ebp $T1 4 - ^ = $ebx $T1 8 - ^ = \0",
            )
            .as_bytes()
        )
    );

    let b = codeview_case("i386", "two frame descriptions sharing a string table");
    let (s, rel) = codeview_stream(&b);
    assert_eq!(rel.len(), 2);
    assert_eq!(u32at(s, 4), 0xf3);
    assert_eq!(u32at(s, 8), 48);
    for offset in [60, 104] {
        assert_eq!(u32at(s, offset), 0xf5);
        assert_eq!(u32at(s, offset + 12 + 20), 1);
    }
}

#[test]
fn i386_frame_data_requires_a_consistent_procedure() {
    for (src, want) in [
        (".cv_fpo_endproc", "preceding"),
        (".cv_fpo_data foo", "no completed FPO"),
        (".cv_fpo_proc f 0", "missing `.cv_fpo_endproc`"),
        (".cv_fpo_proc f 0\n.cv_fpo_proc g 4", "opening a new"),
        (
            ".cv_fpo_proc f 0\n.cv_fpo_pushreg %ebx\n.cv_fpo_endproc",
            "missing `.cv_fpo_endprologue`",
        ),
        (
            ".cv_fpo_proc f 0\n.cv_fpo_endprologue\n.cv_fpo_setframe %ebp",
            "must precede",
        ),
        (".cv_fpo_proc f 0\n.cv_fpo_pushreg %rbp", "32-bit i386"),
        (".cv_fpo_proc f 0\n.cv_fpo_stackalign 8", "frame register"),
        (
            ".cv_fpo_proc f 0\n.cv_fpo_setframe %ebp\n.cv_fpo_stackalign 12",
            "power of two",
        ),
        (".cv_fpo_proc f 4294967296", "out of range"),
        (
            ".cv_fpo_proc f 0\n.data\n.cv_fpo_endproc",
            "procedure's section",
        ),
        (
            concat!(
                "f: .cv_fpo_proc f 0\n.cv_fpo_stackalloc 4294967295\n.cv_fpo_pushreg %ebx\n",
                ".cv_fpo_endprologue\n.cv_fpo_endproc\n.cv_fpo_data f"
            ),
            "frame size exceeds",
        ),
    ] {
        let e = errors("i386", Format::Coff, &format!("{src}\n"));
        assert!(e.contains(want), "{src}\n{e}");
    }
}
