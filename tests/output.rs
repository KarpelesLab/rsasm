//! Object and flat-binary output.

#![cfg(feature = "x86")]

mod common;
use common::*;

use rsasm::output;

fn elf(src: &str) -> Vec<u8> {
    elf_for("x86-64", src)
}

fn elf_for(arch: &str, src: &str) -> Vec<u8> {
    let asm = assemble_for(arch, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    output::elf::build(&asm).expect("ELF output")
}

fn u16at(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn u32at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}
fn u64at(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

/// Section headers as (name, type, flags, size).
fn sections_of(b: &[u8]) -> Vec<(String, u32, u64, u64)> {
    let shoff = u64at(b, 0x28) as usize;
    let shnum = u16at(b, 0x3c) as usize;
    let shstrndx = u16at(b, 0x3e) as usize;
    let strtab_off = u64at(b, shoff + shstrndx * 64 + 0x18) as usize;
    (0..shnum)
        .map(|i| {
            let sh = shoff + i * 64;
            let name_off = strtab_off + u32at(b, sh) as usize;
            let end = b[name_off..].iter().position(|&c| c == 0).unwrap() + name_off;
            (
                String::from_utf8_lossy(&b[name_off..end]).into_owned(),
                u32at(b, sh + 4),
                u64at(b, sh + 8),
                u64at(b, sh + 0x20),
            )
        })
        .collect()
}

#[test]
fn elf_header_is_well_formed() {
    let b = elf("nop\n");
    assert_eq!(&b[..4], b"\x7fELF");
    assert_eq!(b[4], 2, "ELFCLASS64");
    assert_eq!(b[5], 1, "little endian");
    assert_eq!(b[6], 1, "version");
    assert_eq!(u16at(&b, 0x10), 1, "ET_REL");
    assert_eq!(u16at(&b, 0x12), 62, "EM_X86_64");
    assert_eq!(u16at(&b, 0x34), 64, "e_ehsize");
    assert_eq!(u16at(&b, 0x3a), 64, "e_shentsize");
    // Section headers must lie inside the file.
    let shoff = u64at(&b, 0x28) as usize;
    let shnum = u16at(&b, 0x3c) as usize;
    assert_eq!(shoff + shnum * 64, b.len());
}

#[test]
fn sections_carry_the_right_types_and_flags() {
    let b =
        elf(".text\nnop\n.data\n.byte 1\n.bss\n.space 8\n.section .note.x,\"\",@note\n.byte 0\n");
    let secs = sections_of(&b);
    let find = |n: &str| {
        secs.iter()
            .find(|s| s.0 == n)
            .unwrap_or_else(|| panic!("no {n}"))
    };

    // SHT_PROGBITS = 1, SHT_NOBITS = 8, SHT_NOTE = 7.
    // SHF_ALLOC = 2, SHF_EXECINSTR = 4, SHF_WRITE = 1.
    assert_eq!(find(".text").1, 1);
    assert_eq!(find(".text").2, 2 | 4);
    assert_eq!(find(".data").2, 2 | 1);
    assert_eq!(find(".bss").1, 8);
    assert_eq!(find(".bss").3, 8, ".bss has a size but no file content");
    assert_eq!(find(".note.x").1, 7);
    assert!(secs.iter().any(|s| s.0 == ".symtab"));
    assert!(secs.iter().any(|s| s.0 == ".strtab"));
    assert!(secs.iter().any(|s| s.0 == ".shstrtab"));
    // The null header comes first and stays empty.
    assert_eq!(secs[0].0, "");
    assert_eq!(secs[0].1, 0);
}

#[test]
fn explicit_empty_sections_survive_without_labels() {
    let b =
        elf(".section .note.GNU-stack,\"\",@progbits\n.data\n.pushsection .other\n.popsection\n");
    let secs = sections_of(&b);
    assert!(secs.contains(&(".note.GNU-stack".into(), 1, 0, 0)));
    assert!(secs.contains(&(".other".into(), 1, 0, 0)));
    assert!(secs.contains(&(".data".into(), 1, 3, 0)));
    assert!(!secs.iter().any(|s| s.0 == ".text"), "implicit section");
}

#[test]
fn elf_stack_options_preserve_explicit_source_requirements() {
    use rsasm::assembler::{Assembler, Options};

    for (exec, source, expected_flags) in [
        (false, "nop", 0),
        (true, "nop", 4),
        (false, ".section .note.GNU-stack,\"x\",@progbits", 4),
        (true, ".section .note.GNU-stack,\"\",@progbits", 4),
        (
            false,
            ".section .note.GNU-stack,\"\"\n.section .note.GNU-stack,\"x\"",
            4,
        ),
    ] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            Options::new().with_executable_stack(exec),
        );
        asm.assemble_str("test.s", source);
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        let sections = sections_of(&output::elf::build(&asm).unwrap());
        let mut markers = sections.iter().filter(|s| s.0 == ".note.GNU-stack");
        let marker = markers.next().unwrap();
        assert_eq!((marker.2, marker.3), (expected_flags, 0));
        assert!(markers.next().is_none());
    }
}

#[test]
fn elf_types_and_entry_sizes_survive_section_switches() {
    let src = concat!(
        ".section .rodata.str1.1,\"aMS\",@progbits,1\n.asciz \"a\"\n",
        ".text\nf: ret\n.section .rodata.str1.1\n.asciz \"b\"\n",
        ".section .init_array,\"aw\",@init_array\n.quad f\n",
        ".section .fini_array.65535\n",
        ".section .custom,\"aw\",%preinit_array\n",
        ".section .vendor,\"\",@0x7000001e\n",
        ".section .numeric,\"aw\",@8\n.space 3\n",
    );
    let b = elf(src);
    let secs = sections_of(&b);
    let shoff = u64at(&b, 0x28) as usize;
    let check = |name: &str, ty, flags, size, entsize| {
        let i = secs.iter().position(|s| s.0 == name).unwrap();
        assert_eq!(secs[i], (name.to_owned(), ty, flags, size));
        assert_eq!(u64at(&b, shoff + i * 64 + 56), entsize, "{name}");
    };
    check(".rodata.str1.1", 1, 0x32, 4, 1);
    check(".init_array", 14, 3, 8, 8);
    check(".fini_array.65535", 15, 3, 0, 8);
    check(".custom", 16, 3, 0, 8);
    check(".vendor", 0x7000001e, 0, 0, 0);
    check(".numeric", 8, 3, 3, 0);

    let b = elf_for("i386", ".section .callbacks,\"aw\",@14\n.long f\n");
    let i = sections_of32(&b)
        .iter()
        .position(|s| s.0 == ".callbacks")
        .unwrap();
    assert_eq!(u32at(&b, u32at(&b, 0x20) as usize + i * 40 + 36), 4);

    assert!(errors(".section .x,\"a\",@typo\n").contains("unsupported ELF section type"));
    assert!(errors(".section .x,\"a\",@0x100000000\n").contains("invalid ELF section type"));
    assert!(errors(".section .x,\"aM\",@progbits,0\n").contains("positive entry size"));
}

#[test]
#[cfg(feature = "link")]
fn split_dwarf_line_lengths_exclude_duplicate_comdat_code_after_linking() {
    use rsasm::assembler::{Assembler, Options};
    use rsasm::{diag::DiagBag, link};
    let mut objects = vec![];
    let mut lengths = vec![];
    for (entry, file) in [("_start", "one.s"), ("other", "two.s")] {
        let options = Options::new()
            .with_debug_source(true)
            .with_dwarf_sections(true);
        let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
        asm.assemble_str(
            file,
            &format!(
                ".globl {entry}\n{entry}: call shared\n\
             .section .text.shared,\"axG\",@progbits,shared,comdat\n\
             .globl shared\nshared: ret\n",
            ),
        );
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        let mut size = section(&asm, ".debug_line").len();
        if objects.is_empty() {
            size += section(&asm, ".debug_line.text.shared").len();
        }
        lengths.push(size);
        objects.push((file.into(), output::elf::build(&asm).unwrap()));
    }
    let image = link::link(objects, &link::Options::new(), &mut DiagBag::new()).unwrap();
    let sections = sections_of(&image);
    let line = sections.iter().position(|s| s.0 == ".debug_line").unwrap();
    let header = u64at(&image, 0x28) as usize + line * 64;
    let mut pos = u64at(&image, header + 0x18) as usize;
    assert_eq!(sections[line].3 as usize, lengths.iter().sum::<usize>());
    for size in lengths {
        assert_eq!(u32at(&image, pos) as usize + 4, size);
        pos += size;
    }
}

#[test]
fn elf_groups_link_their_signature_members_and_relocations() {
    let b = elf(concat!(
        ".section .text.f,\"axG\",@progbits,f,comdat\n.weak f\nf: ret\n",
        ".section .rodata,\"aMG\",@progbits,4,f,comdat\n.long f\n",
        ".section .rodata,\"aG\",@progbits,other\n.byte 1\n",
        ".section .rodata,\"aMG\",@progbits,4,f,comdat\n.long 2\n",
    ));
    let sections = sections_of(&b);
    let symbols = symbols_of(&b);
    let header = |i| u64at(&b, 0x28) as usize + i * 64;
    let groups: Vec<_> = sections
        .iter()
        .enumerate()
        .filter(|(_, section)| section.1 == 17)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(groups.len(), 2);
    let check_group = |index, signature: &str, comdat, members: &[(&str, u64)]| {
        let sh = header(index);
        let offset = u64at(&b, sh + 24) as usize;
        assert_eq!(sections[u32at(&b, sh + 40) as usize].0, ".symtab");
        let symbol = &symbols[u32at(&b, sh + 44) as usize];
        assert_eq!(symbol.0, signature);
        assert_eq!(u32at(&b, offset), comdat);
        assert_eq!(u64at(&b, sh + 32), (members.len() as u64 + 1) * 4);
        for (n, &(name, size)) in members.iter().enumerate() {
            let i = u32at(&b, offset + 4 + 4 * n) as usize;
            assert!(i > index);
            let section = &sections[i];
            assert_eq!(section.0, name);
            assert_ne!(section.2 & 0x200, 0, "SHF_GROUP");
            assert_eq!(section.3, size);
        }
        (symbol.1, symbol.2 as usize)
    };
    let (info, index) = check_group(
        groups[0],
        "f",
        1,
        &[(".text.f", 1), (".rodata", 8), (".rela.rodata", 24)],
    );
    assert_eq!(info >> 4, 2, "weak definition");
    assert_eq!(sections[index].0, ".text.f");
    // A signature with no definition becomes a local on the group itself.
    assert_eq!(
        check_group(groups[1], "other", 0, &[(".rodata", 1)]),
        (0, groups[1])
    );

    assert!(errors(".section .a,\"aG\",@progbits\n").contains("group signature"));
    assert!(errors(".section .a,\"aG\",@progbits,x,other\n").contains("comdat"));
}

/// LLVM Extensions, SHT_LLVM_ADDRSIG. Missing tables and explicit empty
/// tables have different meanings, and the payload indexes the final symtab.
#[test]
fn elf_address_significance_uses_final_symbol_indices() {
    let table = |b: &[u8]| {
        let secs = sections_of(b);
        let i = secs.iter().position(|s| s.0 == ".llvm_addrsig")?;
        let sh = u64at(b, 0x28) as usize + i * 64;
        assert_eq!(secs[i].1, 0x6fff_4c03, "SHT_LLVM_ADDRSIG");
        assert_eq!(secs[i].2, 0x8000_0000, "SHF_EXCLUDE");
        assert_eq!(secs[u32at(b, sh + 40) as usize].0, ".symtab");
        let start = u64at(b, sh + 24) as usize;
        Some(b[start..start + secs[i].3 as usize].to_vec())
    };
    assert_eq!(table(&elf("f: ret\n.addrsig_sym f\n")), None);
    assert_eq!(table(&elf(".addrsig\n.addrsig_sym unused\n")), Some(vec![]));

    let b = elf(concat!(
        ".addrsig\n.addrsig_sym f\n.addrsig_sym .Lprivate\n",
        ".addrsig_sym unused\n.addrsig_sym f\n",
        ".globl f\nf: ret\n.data\n.Lprivate: .long 0\n",
    ));
    let entries = table(&b).unwrap();
    assert_eq!(entries.len(), 3);
    let symbols = symbols_of(&b);
    assert_eq!(symbols[entries[0] as usize].0, "f");
    let private = &symbols[entries[1] as usize];
    assert_eq!(private.1 & 15, 3, "STT_SECTION");
    assert_eq!(sections_of(&b)[private.2 as usize].0, ".data");
    assert_eq!(entries[2], entries[0]);
    assert!(!symbols.iter().any(|s| s.0 == "unused"));

    // A symbol index of 128 needs two ULEB128 bytes.
    let mut src = String::from(".addrsig\n");
    for i in 1..=128 {
        src.push_str(&format!("label{i}: nop\n"));
    }
    src.push_str(".addrsig_sym label128\n");
    let b = elf(&src);
    assert_eq!(symbols_of(&b)[128].0, "label128");
    assert_eq!(table(&b), Some(vec![0x80, 1]));
}

#[test]
fn built_in_section_names_carry_their_own_flags() {
    // Every expectation is `x86_64-elf-as --64`'s for the same source. GNU as
    // opens `.text`, `.data` and `.bss` before it reads a line, so a
    // `.section` naming one of them describes a section that already exists
    // and the description is ignored. For a name it knows but has not opened,
    // it adds the name's own flags to what was written where the two agree,
    // and takes what was written where they do not; `M` and `S` describe the
    // contents rather than the mapping and never disagree. A name it does not
    // know starts with no flags of its own, so `.textfoo` is neither
    // allocated nor executable and `.bssfoo` holds bits.
    let b = elf(concat!(
        ".section .data,\"awT\"\n.byte 1\n",
        ".section .bss,\"awT\",@nobits\n.space 4\n",
        ".section .text,\"aw\"\n.byte 1\n",
        ".section .text.hot,\"a\"\n.byte 1\n",
        ".section .rodata.str1.1,\"aMS\",@progbits,1\n.asciz \"a\"\n",
        ".section .tdata.x,\"aw\"\n.byte 1\n",
        ".section .init,\"aw\"\n.byte 1\n",
        ".section .rodata.x,\"ax\"\n.byte 1\n",
        ".section .textfoo\n.byte 1\n",
        ".section .bssfoo\n.byte 1\n",
    ));
    let secs = sections_of(&b);
    let flags = |n: &str| {
        secs.iter()
            .find(|s| s.0 == n)
            .unwrap_or_else(|| panic!("no {n}"))
            .2
    };
    let kind = |n: &str| {
        secs.iter()
            .find(|s| s.0 == n)
            .unwrap_or_else(|| panic!("no {n}"))
            .1
    };
    // SHF_WRITE = 1, SHF_ALLOC = 2, SHF_EXECINSTR = 4, SHF_MERGE = 0x10,
    // SHF_STRINGS = 0x20, SHF_TLS = 0x400.
    assert_eq!(flags(".data"), 3, "the T on .data is ignored");
    assert_eq!((kind(".bss"), flags(".bss")), (8, 3));
    assert_eq!(flags(".text"), 6, "the w on .text is ignored");
    assert_eq!(flags(".text.hot"), 6, "executable by name");
    assert_eq!(flags(".rodata.str1.1"), 0x32);
    assert_eq!(flags(".tdata.x"), 0x403, "thread-local by name");
    assert_eq!(flags(".init"), 3, "w disagrees with x, so w alone stands");
    assert_eq!(
        flags(".rodata.x"),
        6,
        "x disagrees with w, so x alone stands"
    );
    assert_eq!((kind(".textfoo"), flags(".textfoo")), (1, 0));
    assert_eq!((kind(".bssfoo"), flags(".bssfoo")), (1, 0));
}

#[test]
fn a_difference_from_a_label_in_the_same_section_is_pc_relative() {
    // GNU as: `x + 0`, `x + 4`, `x + 4` and `.text + a`, all R_X86_64_PC32
    // (type 2), with zeroed fields.
    let asm = assemble(
        ".data\n.long 0\n.long x-.\nL: .long x-.+4\n.long x-L\n.long y-L+2\n\
         .text\ny: .long 0\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let got: Vec<(u64, u32, String, i64)> = asm
        .relocs
        .iter()
        .map(|r| {
            (
                r.offset,
                r.kind,
                asm.display_name(r.symbol.unwrap()),
                r.addend,
            )
        })
        .collect();
    let want: Vec<(u64, u32, String, i64)> = vec![
        (4, 2, "x".into(), 0),
        (8, 2, "x".into(), 4),
        (12, 2, "x".into(), 4),
        (16, 2, ".text".into(), 10),
    ];
    assert_eq!(got, want);
    assert_eq!(hex(&section(&asm, ".data")), "00 ".repeat(19) + "00");
    // A label in another section still has no single-relocation form.
    assert!(errors(".data\nL: .long 0\n.text\n.long x-L\n").contains("different sections"));
}

#[test]
fn a_branch_to_a_plain_address_is_relocated_against_no_symbol() {
    // GNU as: both fields zero, relocated against *ABS* with addends 0xffc
    // and 0x1ffc. (GNU as picks R_X86_64_PC32; rsasm's R_X86_64_PLT32 links
    // identically for a symbol that cannot be preempted.)
    let asm = assemble("nop\ncall 0x1000\njmp F\nF = 0x2000\n");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&text("nop\ncall 0x1000\njmp F\nF = 0x2000\n")),
        "90 e8 00 00 00 00 e9 00 00 00 00"
    );
    let got: Vec<(u64, Option<_>, i64)> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.symbol, r.addend))
        .collect();
    assert_eq!(got, vec![(2, None, 0xffc), (7, None, 0x1ffc)]);
    // A flat image knows where the field is, and resolves it.
    let flat = assemble_flat("nop\ncall 0x1000\n", 0);
    assert!(flat.relocs.is_empty());
}

#[test]
fn relocations_are_emitted_for_unresolved_references() {
    let asm = assemble("call printf@PLT\nmovq gvar(%rip), %rax\n.quad gvar\n");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(asm.relocs.len(), 3);
    // R_X86_64_PLT32 = 4, PC32 = 2, 64 = 1.
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, vec![4, 2, 1]);
    // A PC-relative field is biased by its own width.
    assert_eq!(asm.relocs[0].addend, -4);
    assert_eq!(asm.relocs[1].addend, -4);
    assert_eq!(asm.relocs[2].addend, 0);
    // The object must actually contain a .rela.text.
    let b = output::elf::build(&asm).unwrap();
    assert!(
        sections_of(&b)
            .iter()
            .any(|s| s.0 == ".rela.text" && s.1 == 4)
    );
}

#[test]
fn local_references_relocate_against_their_section() {
    // A reference to a local label in another section goes through that
    // section's symbol, with the label's offset folded into the addend.
    let asm = assemble(".data\n.byte 0\nlocal: .byte 0\n.text\n.quad local\n");
    assert_eq!(asm.relocs.len(), 1);
    let r = &asm.relocs[0];
    assert_eq!(r.addend, 1, "the label's offset becomes the addend");
    assert_eq!(
        rsasm::symbol::SymType::Section,
        asm.symbols.get(r.symbol.unwrap()).ty
    );
}

#[test]
fn same_section_references_need_no_relocation() {
    let asm = assemble("target: nop\njmp target\ncall target\n");
    assert!(asm.relocs.is_empty(), "{:?}", asm.relocs);
}

#[test]
fn flat_binary_places_sections_at_their_addresses() {
    let asm = assemble_flat(".text\nnop\n.data\n.byte 0xaa\n", 0x1000);
    let out = output::raw::build(&asm).unwrap();
    // .text is one byte, .data follows it.
    assert_eq!(out, vec![0x90, 0xaa]);

    // A flat image resolves absolute references rather than deferring them.
    let asm = assemble_flat(".text\nfoo:\n.quad foo\n", 0x1000);
    let out = output::raw::build(&asm).unwrap();
    assert_eq!(u64::from_le_bytes(out[..8].try_into().unwrap()), 0x1000);
    assert!(asm.relocs.is_empty());
}

#[test]
fn flat_binary_resolves_references_across_sections() {
    // A PC-relative reference into another section cannot be resolved while
    // the sections are still floating, but a flat image has real addresses,
    // so it must not be deferred to a relocation that nobody will apply.
    let asm = assemble_flat(
        ".text\nleaq msg(%rip), %rsi\n.section .rodata\nmsg: .ascii \"hi\"\n",
        0,
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert!(asm.relocs.is_empty(), "{:?}", asm.relocs);
    let out = output::raw::build(&asm).unwrap();
    // `lea` is 7 bytes, so the next instruction is at 7 and .rodata at 7 too.
    assert_eq!(&out[..7], &[0x48, 0x8d, 0x35, 0x00, 0x00, 0x00, 0x00]);
    assert_eq!(&out[7..], b"hi");
}

#[test]
fn flat_binary_reports_undefined_symbols() {
    let arch = rsasm::arch::lookup("x86-64").unwrap();
    let options = rsasm::assembler::Options::new().with_relocatable(false);
    let mut asm = rsasm::assembler::Assembler::new(arch, options);
    asm.assemble_str("t.s", ".quad nosuch\n");
    asm.finish();
    let e = asm.diags.render(&asm.sm, false);
    assert!(e.contains("undefined symbol `nosuch`"), "{e}");
}

#[test]
fn empty_input_produces_a_valid_object() {
    let b = elf("");
    assert_eq!(&b[..4], b"\x7fELF");
    // Even with nothing in it, the tables are present and consistent.
    let secs = sections_of(&b);
    assert!(secs.iter().any(|s| s.0 == ".symtab"));
}

// ---- ELF32 ---------------------------------------------------------------
//
// The x86 backend has both i386 and x32 ELF32 objects.

#[test]
fn elf32_header_matches_the_class() {
    let b = elf_for("i386", "nop\n");
    assert_eq!(&b[..4], b"\x7fELF");
    assert_eq!(b[4], 1, "ELFCLASS32");
    assert_eq!(u16::from_le_bytes([b[0x10], b[0x11]]), 1, "ET_REL");
    assert_eq!(u16::from_le_bytes([b[0x12], b[0x13]]), 3, "EM_386");
    // ELF32 headers are smaller, and e_shoff is 32 bits at a different offset.
    assert_eq!(u16::from_le_bytes([b[0x28], b[0x29]]), 52, "e_ehsize");
    assert_eq!(u16::from_le_bytes([b[0x2e], b[0x2f]]), 40, "e_shentsize");
    let shoff = u32at(&b, 0x20) as usize;
    let shnum = u16::from_le_bytes([b[0x30], b[0x31]]) as usize;
    assert_eq!(shoff + shnum * 40, b.len(), "section headers end the file");
}

#[test]
fn elf32_symbols_use_the_32_bit_field_order() {
    // Elf32_Sym puts value and size before info/other/shndx, which Elf64_Sym
    // does not. Getting that wrong still produces a parseable file, so check
    // it directly rather than trusting the shape.
    let b = elf_for("i386", ".globl f\n.type f, @function\nf: nop\n.size f, 1\n");
    let shoff = u32at(&b, 0x20) as usize;
    let shnum = u16::from_le_bytes([b[0x30], b[0x31]]) as usize;
    let shstrndx = u16::from_le_bytes([b[0x32], b[0x33]]) as usize;
    let strtab_off = u32at(&b, shoff + shstrndx * 40 + 0x10) as usize;

    let mut symtab = None;
    for i in 0..shnum {
        let sh = shoff + i * 40;
        let name_off = strtab_off + u32at(&b, sh) as usize;
        let end = b[name_off..].iter().position(|&c| c == 0).unwrap() + name_off;
        if &b[name_off..end] == b".symtab" {
            symtab = Some((u32at(&b, sh + 0x10) as usize, u32at(&b, sh + 0x14) as usize));
        }
    }
    let (off, size) = symtab.expect("no .symtab");
    assert_eq!(size % 16, 0, "Elf32_Sym is 16 bytes");
    // The last symbol is the global `f`: a one-byte function at offset 0.
    let last = off + size - 16;
    assert_eq!(u32at(&b, last + 4), 0, "st_value");
    assert_eq!(u32at(&b, last + 8), 1, "st_size");
    assert_eq!(b[last + 12], (1 << 4) | 2, "STB_GLOBAL | STT_FUNC");
}

#[test]
fn x32_has_amd64_rela_entries_in_an_elf32_object() {
    let src = "movq %rsi,%rax\ncall f\n.dc.a f+4\n.quad f+8\n.code32\ncall f\n.dc.a f\n";
    let b = elf_for("x32", src);
    assert_eq!((b[4], u16at(&b, 18)), (1, 62));
    let secs = sections_of32(&b);
    let rel = secs.iter().position(|s| s.0 == ".rela.text").unwrap();
    assert_eq!((secs[rel].1, secs[rel].3), (4, 60));
    let sh = u32at(&b, 0x20) as usize + rel * 40;
    assert_eq!(u32at(&b, sh + 36), 12);
    let start = u32at(&b, sh + 16) as usize;
    let relocs: Vec<_> = (start..start + 60)
        .step_by(12)
        .map(|i| {
            (
                u32at(&b, i),
                u32at(&b, i + 4) & 255,
                u32at(&b, i + 8) as i32,
            )
        })
        .collect();
    assert_eq!(
        relocs,
        [(4, 4, -4), (8, 10, 4), (12, 1, 8), (21, 2, -4), (25, 10, 0)]
    );
    let asm = assemble_for("x32", src);
    assert!(output::coff::build(&asm).is_err());
    assert!(output::macho::build(&asm).is_err());
}

#[test]
fn x32_unwind_records_keep_amd64_stack_slots_and_use_four_byte_addresses() {
    let asm = assemble_for(
        "x32",
        ".cfi_startproc\npushq %rbp\n.cfi_def_cfa_offset 16\n\
        .cfi_offset 6,-16\nmovl %esp,%ebp\n.cfi_def_cfa_register 6\nleave\n.cfi_def_cfa 7,8\nret\n.cfi_endproc",
    );
    let eh = section(&asm, ".eh_frame");
    assert_eq!(
        asm.sections
            .iter()
            .find(|s| asm.interner.get(s.name) == ".eh_frame")
            .unwrap()
            .align,
        4
    );
    assert_eq!(&eh[12..22], &[1, 0x78, 16, 1, 0x1b, 0x0c, 7, 8, 0x90, 1]);
    assert_eq!(u32at(&eh, 36), 5);
    assert_eq!(
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.kind))
            .collect::<Vec<_>>(),
        [(32, 2)]
    );
}

#[test]
fn x32_rejects_unsupported_large_model_relocations_and_overflowing_addends() {
    for src in [
        ".quad target-.",
        ".quad target@TPOFF",
        ".quad target@DTPOFF",
        ".quad target@GOTOFF",
        ".quad target@GOT",
        ".quad target@GOTPCREL",
        ".quad target@GOTPLT",
        ".quad target@PLTOFF",
        ".quad _GLOBAL_OFFSET_TABLE_",
        ".quad target+2147483648",
        ".quad target-2147483649",
        ".long target+0x100000000",
        ".word target+65536",
        ".byte target-256",
        "movabs $target+0x123456789,%rax",
    ] {
        assert!(errors_for("x32", src).contains("x32"), "{src}");
    }
    elf_for(
        "x32",
        ".quad target@SIZE,target-2147483648,0x1234567890abcdef\n.long target+0xffffffff",
    );
}

#[test]
fn i386_relocations_use_rel_and_carry_the_addend_in_the_field() {
    // i386 is a REL psABI: there is no addend field in the relocation, so the
    // addend has to reach the linker inside the instruction itself.
    let asm = assemble_for("i386", ".long sym + 0x1234\n");
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(asm.relocs[0].addend, 0x1234);
    assert_eq!(section(&asm, ".text"), 0x1234u32.to_le_bytes());

    let b = elf_for("i386", ".long sym + 0x1234\n");
    let secs = sections_of32(&b);
    // SHT_REL = 9, and the entries are 8 bytes rather than 12.
    let rel = secs
        .iter()
        .find(|s| s.0 == ".rel.text")
        .expect("no .rel.text");
    assert_eq!(rel.1, 9, "SHT_REL");
    assert_eq!(rel.3, 8, "one 8-byte Elf32_Rel");
}

#[test]
fn x86_64_still_uses_rela_with_a_clean_field() {
    // The counterpart: a RELA target leaves the field alone, which is what
    // keeps rsasm byte-identical to GNU as here.
    let asm = assemble("call printf@PLT\n");
    assert_eq!(asm.relocs[0].addend, -4);
    assert_eq!(&section(&asm, ".text")[1..5], &[0, 0, 0, 0]);
}

#[test]
// This target has no defined ABI for an ELF container.
#[cfg(feature = "retro")]
fn a_target_narrower_than_elf_allows_is_refused_clearly() {
    let asm = assemble_for("6502", "");
    let e = output::elf::build(&asm).expect_err("6502 has no ELF ABI");
    assert!(e.to_string().contains("-f bin"), "{e}");
}

/// Section headers as (name, type, flags, size), for the 32-bit layout.
fn sections_of32(b: &[u8]) -> Vec<(String, u32, u32, u32)> {
    let shoff = u32at(b, 0x20) as usize;
    let shnum = u16::from_le_bytes([b[0x30], b[0x31]]) as usize;
    let shstrndx = u16::from_le_bytes([b[0x32], b[0x33]]) as usize;
    let strtab_off = u32at(b, shoff + shstrndx * 40 + 0x10) as usize;
    (0..shnum)
        .map(|i| {
            let sh = shoff + i * 40;
            let name_off = strtab_off + u32at(b, sh) as usize;
            let end = b[name_off..].iter().position(|&c| c == 0).unwrap() + name_off;
            (
                String::from_utf8_lossy(&b[name_off..end]).into_owned(),
                u32at(b, sh + 4),
                u32at(b, sh + 8),
                u32at(b, sh + 0x14),
            )
        })
        .collect()
}

#[test]
fn i386_objects_use_i386_relocation_numbers() {
    // They used to carry x86-64 numbers. PC32 and PLT32 happen to coincide,
    // so calls looked fine, but R_386_32 is 1 where R_X86_64_32 is 10, and a
    // 32-bit object with an absolute symbol reference crashed `ld`.
    // Numbers checked against `as --32`.
    let asm = assemble_for(
        "i386",
        "movl $sym, %eax\ncall fn\ncall fn@PLT\n.word sym\n.byte sym\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    // R_386_32, R_386_PC32 (a plain 32-bit call is not routed through the
    // PLT), R_386_PLT32, R_386_16, R_386_8.
    assert_eq!(kinds, vec![1, 2, 4, 20, 22]);
}

#[test]
fn i386_has_no_64_bit_relocation() {
    let e = errors_for("i386", ".quad sym\n");
    assert!(e.contains("no relocation exists"), "{e}");
}

#[test]
fn code32_inside_an_x86_64_object_keeps_x86_64_numbering_and_class() {
    // Numbering follows the object and a plain call follows the mode, both
    // checked against `as --64`: the 64-bit call goes through the PLT, the
    // `.code32` one is PC-relative, and both are R_X86_64_*.
    let src = "call fn\n.code32\nmovl $sym, %eax\ncall fn\n.long sym\n";
    let asm = assemble_for("x86-64", src);
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    // R_X86_64_PLT32, R_X86_64_32, R_X86_64_PC32, R_X86_64_32.
    assert_eq!(kinds, vec![4, 10, 2, 10]);
    // And the file is still ELF64: ending in `.code32` must not turn an
    // x86-64 object into an x32 one.
    let b = output::elf::build(&asm).expect("ELF output");
    assert_eq!(b[4], 2, "ELFCLASS64");
}

#[test]
fn a_relaxable_got_load_takes_the_x_relocation() {
    // The two numbers a linker rewrites a `@GOTPCREL` load through, and the
    // 64-bit form in data. Taken from `x86_64-elf-as --64`, which writes
    // REX_GOTPCRELX (42) for the forms whose rewritten shape keeps a REX
    // prefix (`movq`, and `movl` into an extended register), GOTPCRELX (41)
    // for the rest of the rewritable forms, and plain GOTPCREL (9) for an
    // instruction it cannot rewrite.
    let src = "movq foo@GOTPCREL(%rip), %rax\n\
               movl foo@GOTPCREL(%rip), %eax\n\
               movl foo@GOTPCREL(%rip), %r8d\n\
               movw foo@GOTPCREL(%rip), %ax\n\
               jmp *foo@GOTPCREL(%rip)\n\
               call *foo@GOTPCREL(%rip)\n\
               push foo@GOTPCREL(%rip)\n\
               testl %eax, foo@GOTPCREL(%rip)\n\
               addq foo@GOTPCREL(%rip), %rax\n\
               incl foo@GOTPCREL(%rip)\n\
               leaq foo@GOTPCREL(%rip), %rax\n\
               movq %rax, foo@GOTPCREL(%rip)\n\
               .quad foo@GOTPCREL\n\
               .long foo@GOTPCREL\n";
    let asm = assemble_for("x86-64", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![42, 41, 42, 9, 41, 41, 41, 41, 42, 9, 9, 9, 28, 9]
    );
}

#[test]
fn an_i386_got_load_takes_got32x_only_where_it_is_relaxable() {
    // `as --32`: the `mov` load and the indirect jump are rewritable
    // (R_386_GOT32X, 43), the increment is not (R_386_GOT32, 3).
    let src = "movl foo@GOT(%ebx), %eax\njmp *foo@GOT(%ebx)\nincl foo@GOT(%ebx)\n";
    let asm = assemble_for("i386", src);
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, vec![43, 43, 3]);
}

/// Symbols as (name, st_info, st_shndx, st_value, st_size), from an ELF64
/// object's `.symtab`.
fn symbols_of(b: &[u8]) -> Vec<(String, u8, u16, u64, u64)> {
    let shoff = u64at(b, 0x28) as usize;
    let shnum = u16at(b, 0x3c) as usize;
    let header = |i: usize| shoff + i * 64;
    let symtab = (0..shnum)
        .map(header)
        .find(|&sh| u32at(b, sh + 4) == 2)
        .expect("no .symtab");
    let (off, size) = (
        u64at(b, symtab + 0x18) as usize,
        u64at(b, symtab + 0x20) as usize,
    );
    let strtab = header(u32at(b, symtab + 0x28) as usize);
    let str_off = u64at(b, strtab + 0x18) as usize;
    (0..size / 24)
        .map(|i| {
            let s = off + i * 24;
            let name = str_off + u32at(b, s) as usize;
            let end = b[name..].iter().position(|&c| c == 0).unwrap() + name;
            (
                String::from_utf8_lossy(&b[name..end]).into_owned(),
                b[s + 4],
                u16at(b, s + 6),
                u64at(b, s + 8),
                u64at(b, s + 16),
            )
        })
        .collect()
}

#[test]
fn struct_labels_use_shn_abs_without_an_extra_output_section() {
    let bytes = elf(".globl field\n.struct 8\nfield: .short 0\nend:\n.text\n.long field,end");
    let syms = symbols_of(&bytes);
    assert!(syms.contains(&("field".into(), 0x10, 0xfff1, 8, 0)));
    assert!(syms.contains(&("end".into(), 0, 0xfff1, 10, 0)));
    assert_eq!(sections_of(&bytes).iter().filter(|s| s.1 == 1).count(), 1);
}

#[test]
fn indirect_function_aliases_copy_the_resolver_size_and_keep_their_type() {
    for ty in [
        ",@gnu_indirect_function",
        ",%gnu_indirect_function",
        ",\"gnu_indirect_function\"",
        " STT_GNU_IFUNC",
        ",10",
    ] {
        for alias in [".set pick,resolver", "pick = resolver"] {
            // GCC emits .set, Clang uses = and adds a forward function
            // alias for target_clones.
            let src = format!(
                ".weak compat\n.type compat,@function\ncompat=pick\n\
                 nop\n.type resolver,@function\nresolver: ret\n.size resolver,.-resolver\n\
                 .globl pick\n.type pick{ty}\n{alias}\n.type pick,@function\n"
            );
            let bytes = elf(&src);
            assert_eq!(bytes[7], 3); // ELFOSABI_GNU
            let syms = symbols_of(&bytes);
            for (name, info) in [("resolver", 2), ("pick", 0x1a), ("compat", 0x2a)] {
                assert!(
                    syms.contains(&(name.into(), info, 1, 1, 1)),
                    "{src}\n{syms:?}"
                );
            }
        }
    }
}

#[test]
fn unique_objects_have_gnu_binding_only_on_definitions() {
    let bytes = elf(
        ".globl shared\n.type shared,@gnu_unique_object\nshared: .long 7\n.size shared,4\n\
         .weak inline_var\n.type inline_var,@gnu_unique_object\ninline_var: .byte 1\n\
         .local local\n.type local,@gnu_unique_object\nlocal: .byte 2\n\
         .type ext,@gnu_unique_object\n.quad ext\ncopy=shared\n",
    );
    assert_eq!(bytes[7], 3);
    let syms = symbols_of(&bytes);
    assert!(syms.contains(&("shared".into(), 0xa1, 1, 0, 4)));
    assert!(syms.contains(&("inline_var".into(), 0xa1, 1, 4, 0)));
    assert!(syms.contains(&("local".into(), 1, 1, 5, 0)));
    assert!(syms.contains(&("ext".into(), 0x11, 0, 0, 0)));
    assert!(syms.contains(&("copy".into(), 1, 1, 0, 4)));
    assert_eq!(elf(".type obj,@object\nobj: .long 0")[7], 0);
}

#[test]
fn bare_file_names_identify_their_locals_without_shadowing_labels() {
    let syms = symbols_of(&elf(
        ".file \"source\"\n.file 1 \"dwarf.c\"\nsource: ret\n.file \"src/other.c\"\n\
         second: ret\n.file \"source\"\n.quad source\n",
    ));
    let file = ("source".into(), 4, 0xfff1, 0, 0);
    assert_eq!(syms[1], file);
    assert_eq!(syms.last().unwrap(), &file);
    assert!(syms.windows(3).any(|s| s
        == [
            ("source".into(), 0, 1, 0, 0),
            ("src/other.c".into(), 4, 0xfff1, 0, 0),
            ("second".into(), 0, 1, 1, 0),
        ]));
    assert!(!syms.iter().any(|s| s.0 == "dwarf.c"));
}

#[test]
fn elf_ident_and_version_emit_non_allocated_metadata_without_switching_sections() {
    let asm = assemble(
        ".text\n.byte 1\n.data\n.byte 2\n.ident \"one\", \"t\" \"wo\"\n\
         .version \"v1\"\n.ident \"third\"\n.version \"test\"\n.byte 3\n.previous\n.byte 4\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(section(&asm, ".text"), [1, 4]);
    assert_eq!(section(&asm, ".data"), [2, 3]);
    assert_eq!(section(&asm, ".comment"), b"\0one\0two\0third\0");
    assert_eq!(
        section(&asm, ".note"),
        b"\x03\0\0\0\0\0\0\0\x01\0\0\0v1\0\0\x05\0\0\0\0\0\0\0\x01\0\0\0test\0\0\0\0"
    );
    let b = output::elf::build(&asm).unwrap();
    let secs = sections_of(&b);
    let header =
        |name: &str| u64at(&b, 0x28) as usize + secs.iter().position(|s| s.0 == name).unwrap() * 64;
    assert!(secs.contains(&(".comment".into(), 1, 0x30, 15)));
    assert_eq!(u64at(&b, header(".comment") + 56), 1);
    assert!(secs.contains(&(".note".into(), 7, 0, 36)));
    assert_eq!(u64at(&b, header(".note") + 48), 4);
}

#[cfg(feature = "sparc")]
#[test]
fn version_notes_use_target_byte_order_and_literal_escapes() {
    let asm = assemble_for("sparc", r#".version "v\n""#);
    assert_eq!(
        section(&asm, ".note"),
        b"\0\0\0\x04\0\0\0\0\0\0\0\x01v\\n\0"
    );
}

#[test]
fn elf_metadata_rejects_non_strings() {
    for src in [
        ".file",
        ".file foo",
        ".ident 9",
        ".version",
        ".version 1",
        ".version \"a\" \"b\"",
    ] {
        assert!(assemble(src).diags.has_errors(), "{src}");
    }
}

#[test]
fn weakref_weakens_only_undefined_targets_with_no_direct_references() {
    let syms = symbols_of(&elf(".quad optional,via_later,before\n\
         .weakref optional,first\n.weakref first,external\n\
         .weakref via_later,later\n.weakref via_before,before\n.quad via_before,later\n\
         .weakref via_declared,declared\n.globl declared\n.quad via_declared\n\
         .weakref via_explicit,explicit\n.weak explicit\n.quad explicit\n\
         .weakref unused,missing\n.weakref via_here,here\nhere: .quad via_here\n"));
    for name in ["external", "explicit"] {
        assert!(syms.contains(&(name.into(), 0x20, 0, 0, 0)));
    }
    for name in ["before", "later", "declared"] {
        assert!(syms.contains(&(name.into(), 0x10, 0, 0, 0)));
    }
    assert!(syms.contains(&("here".into(), 0, 1, 56, 0)));
    assert!(!syms.iter().any(|s| s.0.starts_with("via_")
        || matches!(s.0.as_str(), "optional" | "first" | "unused" | "missing")));
}

#[test]
fn weakref_aliases_are_defined_once_and_cannot_form_cycles() {
    assert_eq!(text(".weakref a,t\n.ifdef a\n.byte 42\n.endif"), [42]);
    for src in [
        ".weakref a,a",
        ".weakref a,b\n.weakref b,c\n.weakref c,a",
        ".weakref a,b\n.weakref a,b",
        "a: ret\n.weakref a,b",
        ".weakref a,b\na: ret",
        ".weakref a,b\n.set a,1",
        ".weakref a",
        ".weakref a,b+1",
    ] {
        assert!(assemble(src).diags.has_errors(), "{src}");
    }
}

#[test]
fn versions_copy_the_definition_before_changing_the_original() {
    let b = elf(
        ".globl f,g,h\n.type f,@function\n.symver f,api@LIB_1.0,local\n\
         f: ret\n.size f,.-f\n.symver f,api @ LIB_1.0\n.symver f,\"api@@LIB_2.0\"\n\
         g: ret\n.symver g,get@V,hidden\nh: ret\n.symver h,set@@@V\n",
    );
    let syms = symbols_of(&b);
    assert!(syms.contains(&("f".into(), 2, 1, 0, 1)));
    for name in ["api@LIB_1.0", "api@@LIB_2.0"] {
        assert_eq!(syms.iter().filter(|s| s.0 == name).count(), 1);
        assert!(syms.contains(&(name.into(), 0x12, 1, 0, 1)));
    }
    assert!(!syms.iter().any(|s| s.0 == "h"));
    assert!(syms.contains(&("set@@V".into(), 0x10, 1, 2, 0)));
    let idx = sections_of(&b)
        .iter()
        .position(|s| s.0 == ".symtab")
        .unwrap();
    let start = u64at(&b, u64at(&b, 0x28) as usize + idx * 64 + 24) as usize;
    let other = |name: &str| b[start + syms.iter().position(|s| s.0 == name).unwrap() * 24 + 5];
    assert_eq!(other("g"), 2);
    assert_eq!(other("get@V"), 0);
}

#[test]
fn undefined_versions_are_kept_only_if_referenced() {
    let b = elf(
        ".globl unused\n.symver unused,api@V\n.weak old\n.symver old,api@@@V1\n\
         .quad old,other\n.symver other,api@V2\n",
    );
    let syms = symbols_of(&b);
    assert!(syms.contains(&("api@V1".into(), 0x20, 0, 0, 0)));
    assert!(syms.contains(&("api@V2".into(), 0x10, 0, 0, 0)));
    assert!(
        !syms
            .iter()
            .any(|s| matches!(s.0.as_str(), "old" | "other" | "unused" | "api@V"))
    );
}

#[test]
fn invalid_elf_versions_are_rejected_even_if_unused() {
    for src in [
        ".symver x,api",
        ".symver x,api@@@@V",
        ".symver x,api@V,bad",
        ".symver x,api@@V",
        ".symver x,api@V1\n.symver x,api@V2",
        ".symver x,api@@@V1\n.symver x,api@@@V2\nx:",
        ".symver x,api@V\n.comm x,4,4",
        ".comm x,4,4\n.symver x,api@V",
        ".globl x\nx: .quad x\n.symver x,api@V1,remove\n.symver x,api@V2",
    ] {
        assert!(assemble(src).diags.has_errors(), "{src}");
    }
}

#[test]
fn an_unresolved_alias_keeps_its_undefined_target() {
    for alias in [".set alias,missing+4", "alias = missing+4"] {
        let syms = symbols_of(&elf(&format!(".globl alias\n{alias}")));
        assert!(!syms.iter().any(|s| s.0 == "alias"));
        assert!(syms.contains(&("missing".into(), 0x10, 0, 0, 0)));
    }
    let asm = assemble(".globl alias\n.set alias,missing+4\n.long alias");
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(asm.display_name(asm.relocs[0].symbol.unwrap()), "missing");
    assert_eq!(asm.relocs[0].addend, 4);
    assert!(errors(".set alias,foo-bar").contains("cannot represent"));
    assert!(errors(".set alias,a-b\na: ret\n.data\nb: .byte 0").contains("cannot represent"));
}

#[test]
fn aliases_can_add_a_distance_to_a_relocatable_symbol() {
    let src = ".set first,alias
.set alias,addr + (end-start)
.set ext,missing + (end-start)*2
start: .long first,ext
end:
.data
addr: .quad 0";
    let asm = assemble(src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let syms = symbols_of(&output::elf::build(&asm).unwrap());
    let addr = syms.iter().find(|s| s.0 == "addr").unwrap();
    for name in ["first", "alias"] {
        let sym = syms.iter().find(|s| s.0 == name).unwrap();
        assert_eq!((sym.2, sym.3), (addr.2, 8));
    }
    assert_eq!(asm.relocs.len(), 2);
    assert_eq!(asm.relocs[0].addend, 8);
    assert_eq!(asm.display_name(asm.relocs[1].symbol.unwrap()), "missing");
    assert_eq!(asm.relocs[1].addend, 16);
}

#[test]
fn elf_symbol_sizes_must_be_constant_after_layout() {
    for src in [
        "f: ret\n.size f,typo-f",
        "f: ret\n.size f,f",
        "f: ret\n.data\nend: .size f,end-f",
        "f: ret\n.size f,4/0",
    ] {
        let asm = assemble(src);
        assert!(asm.diags.has_errors(), "{src}");
        assert!(
            asm.diags
                .render(&asm.sm, false)
                .contains("`.size` expression")
        );
        assert!(output::elf::build(&asm).is_err());
    }
    let syms = symbols_of(&elf("f: nop\n.size f,end-f\nret\nend:"));
    assert_eq!(syms.iter().find(|s| s.0 == "f").unwrap().4, 2);
}

#[test]
fn a_symbol_in_a_thread_local_section_is_thread_local() {
    // Every expectation is `x86_64-elf-as --64`'s for the same source. GNU as
    // gives a label in a section with `SHF_TLS` the type `STT_TLS` whatever
    // `.type` says, before or after the label; its value stays the offset in
    // its own section, `.tbss` or `.tdata` alike. `.tdata` and `.tbss` are
    // thread-local by name, or with a suffix after a dot, but `.tdatax` is
    // not.
    let b = elf(concat!(
        ".section .tdata,\"awT\",%progbits\n",
        ".globl tv\ntv: .word 1\nlocv: .word 2\n",
        ".type locv, %function\n",
        ".section .tbss,\"awT\",%nobits\n",
        ".globl bv\nbv: .space 8\ntb2: .space 4\n",
        ".section .tdata.foo\nc: .word 1\n",
        ".section .tdatax\nx: .word 1\n",
        ".section .mytls,\"awT\",%progbits\n",
        ".globl a3\n.type a3, %object\na3: .word 1\n.size a3, 2\n",
        ".set alias, tv\n.globl alias\n",
        ".text\n.type mysym, %tls_object\nmysym:\n",
        ".globl f\n.type f, %tls_object\n",
        ".tls_common tc, 8, 8\n",
    ));
    let secs = sections_of(&b);
    let sec = |n: &str| secs.iter().position(|s| s.0 == n).unwrap() as u16;
    let kind_and_flags = |n: &str| (secs[sec(n) as usize].1, secs[sec(n) as usize].2);
    // SHT_PROGBITS = 1, SHT_NOBITS = 8; SHF_WRITE | SHF_ALLOC | SHF_TLS.
    assert_eq!(kind_and_flags(".tdata"), (1, 0x403));
    assert_eq!(kind_and_flags(".tbss"), (8, 0x403));
    assert_eq!(kind_and_flags(".tdata.foo"), (1, 0x403));
    assert_eq!(kind_and_flags(".tdatax"), (1, 0));
    assert_eq!(kind_and_flags(".mytls"), (1, 0x403));

    let syms = symbols_of(&b);
    let sym = |n: &str| {
        let s = syms
            .iter()
            .find(|s| s.0 == n)
            .unwrap_or_else(|| panic!("no symbol {n}"));
        (s.1, s.2, s.3, s.4)
    };
    const LOCAL_TLS: u8 = 6;
    const GLOBAL_TLS: u8 = (1 << 4) | 6;
    assert_eq!(sym("tv"), (GLOBAL_TLS, sec(".tdata"), 0, 0));
    assert_eq!(sym("locv"), (LOCAL_TLS, sec(".tdata"), 2, 0));
    assert_eq!(sym("bv"), (GLOBAL_TLS, sec(".tbss"), 0, 0));
    assert_eq!(sym("tb2"), (LOCAL_TLS, sec(".tbss"), 8, 0));
    assert_eq!(sym("c"), (LOCAL_TLS, sec(".tdata.foo"), 0, 0));
    assert_eq!(
        sym("x"),
        (0, sec(".tdatax"), 0, 0),
        "STB_LOCAL | STT_NOTYPE"
    );
    assert_eq!(sym("a3"), (GLOBAL_TLS, sec(".mytls"), 0, 2));
    assert_eq!(sym("alias"), (GLOBAL_TLS, sec(".tdata"), 0, 0));
    assert_eq!(sym("mysym"), (LOCAL_TLS, sec(".text"), 0, 0));
    assert_eq!(sym("f"), (GLOBAL_TLS, 0, 0, 0));
    // SHN_COMMON, with the alignment as the value.
    assert_eq!(sym("tc"), (GLOBAL_TLS, 0xfff2, 8, 8));
}

#[test]
fn x86_64_tls_models_take_their_relocations() {
    // `x86_64-elf-as --64`: bytes, offsets, types and addends. The
    // descriptor call's relocation is at the start of the instruction and
    // covers nothing, so `call *x@TLSCALL(%rax)` is `call *(%rax)`.
    let src = "leaq x@TLSGD(%rip), %rdi\n\
               leaq x@TLSLD(%rip), %rdi\n\
               movq x@GOTTPOFF(%rip), %rax\n\
               leaq x@DTPOFF(%rax), %rdx\n\
               movq $x@DTPOFF, %rax\n\
               movq %fs:0, %rax\n\
               leaq x@TPOFF(%rax), %rdx\n\
               movq $x@TPOFF, %rcx\n\
               leaq x@TLSDESC(%rip), %rax\n\
               call *x@TLSCALL(%rax)\n";
    let asm = assemble_for("x86-64", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        hex(&[
            0x48, 0x8d, 0x3d, 0, 0, 0, 0, 0x48, 0x8d, 0x3d, 0, 0, 0, 0, 0x48, 0x8b, 0x05, 0, 0, 0,
            0, 0x48, 0x8d, 0x90, 0, 0, 0, 0, 0x48, 0xc7, 0xc0, 0, 0, 0, 0, 0x64, 0x48, 0x8b, 0x04,
            0x25, 0, 0, 0, 0, 0x48, 0x8d, 0x90, 0, 0, 0, 0, 0x48, 0xc7, 0xc1, 0, 0, 0, 0, 0x48,
            0x8d, 0x05, 0, 0, 0, 0, 0xff, 0x10,
        ])
    );
    let got: Vec<(u64, u32, i64)> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    assert_eq!(
        got,
        vec![
            (0x03, 19, -4), // R_X86_64_TLSGD
            (0x0a, 20, -4), // R_X86_64_TLSLD
            (0x11, 22, -4), // R_X86_64_GOTTPOFF
            (0x18, 21, 0),  // R_X86_64_DTPOFF32
            (0x1f, 21, 0),
            (0x2f, 23, 0), // R_X86_64_TPOFF32
            (0x36, 23, 0),
            (0x3d, 34, -4), // R_X86_64_GOTPC32_TLSDESC
            (0x41, 35, 0),  // R_X86_64_TLSDESC_CALL
        ]
    );

    // In data, only `@DTPOFF` and `@TPOFF` have an eight-byte form.
    let asm = assemble_for(
        "x86-64",
        ".quad x@DTPOFF\n.long x@DTPOFF\n.quad x@TPOFF\n.long x@TPOFF\n",
    );
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, vec![17, 21, 18, 23]);
    assert!(errors_for("x86-64", ".quad x@TLSGD\n").contains("tlsgd"));
}

#[test]
fn i386_tls_models_take_their_relocations() {
    // `x86_64-elf-as --32`, in data, which takes every model the i386 psABI
    // has, and the descriptor call.
    let src = ".long x@TLSDESC, x@TLSGD, x@TLSLDM, x@DTPOFF, x@TPOFF\n\
               .long x@NTPOFF, x@GOTTPOFF, x@GOTNTPOFF, x@INDNTPOFF\n\
               call *x@TLSCALL(%eax)\n";
    let asm = assemble_for("i386", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let got: Vec<(u64, u32)> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
    assert_eq!(
        got,
        vec![
            (0x00, 39), // R_386_TLS_GOTDESC
            (0x04, 18), // R_386_TLS_GD
            (0x08, 19), // R_386_TLS_LDM
            (0x0c, 32), // R_386_TLS_LDO_32
            (0x10, 34), // R_386_TLS_LE_32
            (0x14, 17), // R_386_TLS_LE
            (0x18, 33), // R_386_TLS_IE_32
            (0x1c, 16), // R_386_TLS_GOTIE
            (0x20, 15), // R_386_TLS_IE
            (0x24, 40), // R_386_TLS_DESC_CALL
        ]
    );
}

#[test]
fn tls_models_outside_their_instruction_forms_are_refused() {
    // Each of these is refused by `x86_64-elf-as`: a linker rewrites a TLS
    // access model by its instructions, so only the forms it knows may be
    // written, and the offsets are signed 32-bit relocations that fill
    // neither an unsigned field nor a PC-relative one.
    for (arch, src) in [
        ("x86-64", "movq x@TLSGD(%rip), %rax\n"),
        ("x86-64", "leaq x@TLSGD(%rip), %rax\n"),
        ("x86-64", "leaq x@TLSLD(%rax), %rdi\n"),
        ("x86-64", "leal x@TLSDESC(%rip), %edi\n"),
        ("x86-64", "subq x@GOTTPOFF(%rip), %rax\n"),
        ("x86-64", "movl x@GOTTPOFF(%rip), %eax\n"),
        ("x86-64", "call *x@TLSCALL(%rbx)\n"),
        ("x86-64", "jmp *x@TLSCALL(%rax)\n"),
        ("x86-64", "movl $x@TPOFF, %eax\n"),
        ("x86-64", "movl x@TPOFF(%eax), %edx\n"),
        ("x86-64", "addq x@TPOFF(%rip), %rax\n"),
        ("x86-64", "movw $x@TPOFF, %ax\n"),
        ("x86-64", "leaq x@NTPOFF(%rax), %rdx\n"),
        ("x86-64", ".long x@INDNTPOFF\n"),
        ("i386", "leal x@TLSGD(%eax), %eax\n"),
        ("i386", "leal x@TLSGD(,%ebx,2), %eax\n"),
        ("i386", "leal x@TLSLDM(,%ebx,1), %eax\n"),
        ("i386", "leal x@TLSDESC(%eax), %ecx\n"),
        ("i386", "movl x@GOTTPOFF, %eax\n"),
        ("i386", "movl %eax, x@GOTTPOFF(%ebx)\n"),
        ("i386", "subl x@INDNTPOFF, %eax\n"),
        ("i386", "leal x@TLSLD(%ebx), %eax\n"),
        ("i386", ".long x@TLSCALL\n"),
    ] {
        let e = errors_for(arch, src);
        assert!(e.to_ascii_lowercase().contains("`@"), "{arch}: {src}{e}");
    }
}

#[test]
fn tls_models_need_a_thread_local_variable() {
    // `x86_64-elf-as` refuses the first two with "Accessing `y' as
    // thread-local object", and both references refuse the third: a label
    // outside a thread-local section has no offset in the thread-local
    // block, and a number has none either.
    let e = errors_for("x86-64", "y: movq y@TPOFF, %rax\n");
    assert!(e.contains("defined outside a thread-local section"), "{e}");
    let e = errors_for("x86-64", ".data\nz: .quad z@DTPOFF\n");
    assert!(e.contains("defined outside a thread-local section"), "{e}");
    let e = errors_for("x86-64", ".long 5@TPOFF\n");
    assert!(e.contains("needs a symbol"), "{e}");
    // An undefined one becomes thread-local by being named so.
    let asm = assemble_for("x86-64", "movq ext@TPOFF, %rax\n");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
}

#[test]
fn elf_tentative_definitions_accept_sizes_alignments_and_labels() {
    let b = elf(
        ".type zero,@common\n.type block STT_COMMON\n.common block,12,32\n\
         .type label,5\n.weak label\nlabel: .long 0\n\
         .type tls,@tls_object\n.comm tls,6\n\
         .local sun\n.comm sun,4,\".bss\"\n\
         .comm init,8\n.data\ninit: .quad 1\n\
         .comm tentative,8\n.bss\ntentative:\n",
    );
    let sections = sections_of(&b);
    let index = |name| sections.iter().position(|s| s.0 == name).unwrap() as u16;
    let syms = symbols_of(&b);
    for (name, info, section, value, size) in [
        ("zero", 0x11, 0xfff2, 1, 0),
        ("block", 0x11, 0xfff2, 32, 12),
        ("label", 0x21, index(".text"), 0, 0),
        ("tls", 0x16, 0xfff2, 8, 6),
        ("sun", 0x11, 0xfff2, 4, 4),
        ("init", 0x11, index(".data"), 0, 0),
        ("tentative", 0x11, 0xfff2, 8, 8),
    ] {
        assert!(
            syms.contains(&(name.to_owned(), info, section, value, size)),
            "{name}: {syms:?}"
        );
    }
}

#[test]
fn elf_local_common_keeps_the_previous_size_and_type() {
    let b = elf(".comm a,8\n.local a\n.comm a,3,8\n.type f,@function\n.lcomm f,4\n");
    let bss = sections_of(&b).iter().position(|s| s.0 == ".bss").unwrap() as u16;
    let syms = symbols_of(&b);
    assert!(syms.contains(&("a".into(), 1, bss, 8, 8)));
    assert!(syms.contains(&("f".into(), 2, bss, 16, 4)));
}

#[test]
fn elf_common_rejects_weak_binding_invalid_segments_and_conflicting_definitions() {
    for src in [
        ".weak x\n.comm x,8",
        ".comm x,8\n.weak x",
        ".type x,@common\n.weak x",
        ".weak x\n.tls_common x,8",
    ] {
        assert!(errors(src).contains("both weak and common"), "{src}");
    }
    for src in [
        ".common x,3,\"text\"",
        ".comm x,8\nx: ret",
        ".comm x,8\n.data\n.struct 4\nx:",
        ".comm x,8\n.bss\n.struct 4\nx:",
        ".comm x,8\n.section .data,\"aw\",@progbits,unique,7\nx:",
        ".comm x,8\n.section .bss,\"awG\",@nobits,g,comdat\nx:",
        "x: ret\n.type x,@common",
        ".comm x,8\n.type x,@gnu_unique_object",
    ] {
        assert!(assemble(src).diags.has_errors(), "{src}");
    }
}

#[test]
#[cfg(feature = "riscv")]
fn a_common_block_with_no_alignment_is_aligned_by_its_size() {
    // `riscv64-elf-as`'s values, which every ELF target's GNU as shares: the
    // size rounded up to a power of two, at most 16, and 1 for an empty
    // block; an alignment of 0 counts as none, and any other is kept as
    // written. llvm-mc, the reference `tools/mc-diff` checks RISC-V objects
    // against, aligns all of these to 1.
    let b = elf_for(
        "riscv64",
        concat!(
            ".comm c0, 0\n.comm c1, 1\n.comm c3, 3\n.comm c5, 5\n.comm c9, 9\n",
            ".comm c16, 16\n.comm c100, 100\n.comm czero, 12, 0\n.comm codd, 8, 3\n",
            ".tls_common tc40, 40\n",
        ),
    );
    let syms = symbols_of(&b);
    let value = |n: &str| {
        let s = syms.iter().find(|s| s.0 == n).expect(n);
        assert_eq!(s.2, 0xfff2, "{n} is SHN_COMMON");
        s.3
    };
    for (name, align) in [
        ("c0", 1),
        ("c1", 1),
        ("c3", 4),
        ("c5", 8),
        ("c9", 16),
        ("c16", 16),
        ("c100", 16),
        ("czero", 16),
        ("codd", 3),
        ("tc40", 16),
    ] {
        assert_eq!(value(name), align, "{name}");
    }
}

#[test]
fn elf_local_common_uses_subsection_one_and_restores_the_callers_stream() {
    // GNU as puts local common blocks into .bss 1. They interleave with
    // explicit data there and follow all of .bss 0, even later declarations.
    let b = elf(r#"
        .local local_block, local_tls, large_block
        .comm local_block,4,4
        .bss 1
    middle: .zero 1
        .bss
    head: .zero 3
        .lcomm scratch,2
    tail: .zero 1
        .bss 2
    end: .zero 3
        .tls_common local_tls,8,8
    after: .zero 2
        .section .tbss,"awT",@nobits
        .subsection 1
    tls_tail: .zero 5
        .tls_common tls_global,12,4
        .subsection 0
    tls_head: .zero 2
        .largecomm large_block,4,4
        .section .lbss,"aw",@nobits
    large_head: .zero 3
        .subsection 1
    large_tail: .zero 5
    "#);
    let sections = sections_of(&b);
    let syms = symbols_of(&b);
    for (name, section, offset) in [
        ("head", ".bss", 0),
        ("tail", ".bss", 3),
        ("local_block", ".bss", 4),
        ("middle", ".bss", 8),
        ("scratch", ".bss", 10),
        ("local_tls", ".bss", 16),
        ("end", ".bss", 24),
        ("after", ".bss", 27),
        ("tls_head", ".tbss", 0),
        ("tls_tail", ".tbss", 2),
        ("large_head", ".lbss", 0),
        ("large_block", ".lbss", 4),
        ("large_tail", ".lbss", 8),
    ] {
        let sym = syms.iter().find(|s| s.0 == name).expect(name);
        assert_eq!(sections[sym.2 as usize].0, section, "{name}");
        assert_eq!(sym.3, offset, "{name}");
    }
    assert!(syms.iter().any(|s| s.0 == "local_tls" && s.1 == 6));
    assert!(syms.contains(&("tls_global".into(), 0x16, 0xfff2, 4, 12)));
}

#[test]
#[cfg(feature = "riscv")]
fn lcomm_reserves_its_object_in_bss_aligned_by_its_size() {
    // `riscv64-elf-as`'s layout: `.lcomm` aligns an object of 8 bytes or
    // more to 8, of 4 to 4 and of 2 to 2, and gives the symbol its size and
    // `STT_OBJECT`; a `.comm` of a symbol `.local` named first is reserved in
    // `.bss` too, aligned only as it asks. llvm-mc packs both.
    let b = elf_for(
        "riscv64",
        concat!(
            ".lcomm a1, 1\n.lcomm a4, 4\n.lcomm a3, 3\n.lcomm a17, 17\n",
            ".lcomm a2, 2\n.lcomm a5, 5\n.local l1, l3\n.comm l1, 1\n.comm l3, 3\n",
        ),
    );
    let secs = sections_of(&b);
    let bss = secs.iter().position(|s| s.0 == ".bss").unwrap() as u16;
    let syms = symbols_of(&b);
    let sym = |n: &str| {
        let s = syms.iter().find(|s| s.0 == n).expect(n);
        (s.1, s.2, s.3, s.4)
    };
    const LOCAL_OBJECT: u8 = 1;
    for (name, value, size) in [
        ("a1", 0, 1),
        ("a4", 4, 4),
        ("a3", 8, 3),
        ("a17", 0x10, 17),
        ("a2", 0x22, 2),
        ("a5", 0x24, 5),
        ("l1", 0x29, 1),
        ("l3", 0x2a, 3),
    ] {
        assert_eq!(sym(name), (LOCAL_OBJECT, bss, value, size), "{name}");
    }
}

#[test]
fn gas_extern_leaves_symbols_and_relocations_unchanged() {
    // GNU as accepts .extern for compatibility. A mere declaration adds
    // no symbol, and a later definition can still be local.
    let body = "call helper\nmov caps(%rip), %eax\ncall here\nhere: ret\n";
    let declarations = ".extern unused\n.extern helper\n.extern caps\n.extern here\n";
    assert_eq!(elf(&format!("{declarations}{body}")), elf(body));
}

#[test]
#[cfg(feature = "riscv")]
fn a_symbol_only_a_directive_names_is_written_undefined() {
    // `riscv64-elf-as`'s symbols, the same on every ELF target: `.type`,
    // `.size`, `.local` and a visibility each make a global undefined symbol
    // of a name nothing else mentions, and `.weak` alone makes none, even
    // with `.globl` or `.type` after it. llvm-mc keeps the weak one, leaves
    // the sized one out and makes the `.local` one local.
    let b = elf_for(
        "riscv64",
        concat!(
            ".type t_func, %function\n.type t_obj, %object\n.size s_only, 4\n",
            ".hidden h_only\n.protected p_only\n.internal i_only\n.weak w_only\n",
            ".globl g_only\n.local l_only\n.weak wg\n.globl wg\n.weak wt\n",
            ".type wt, %function\n.type .Lt, %function\n",
        ),
    );
    let syms = symbols_of(&b);
    let sym = |n: &str| syms.iter().find(|s| s.0 == n).map(|s| (s.1, s.2, s.4));
    const GLOBAL: u8 = 1 << 4;
    assert_eq!(sym("t_func"), Some((GLOBAL | 2, 0, 0)));
    assert_eq!(sym("t_obj"), Some((GLOBAL | 1, 0, 0)));
    assert_eq!(sym("s_only"), Some((GLOBAL, 0, 4)));
    for name in ["h_only", "p_only", "i_only", "g_only", "l_only"] {
        assert_eq!(sym(name), Some((GLOBAL, 0, 0)), "{name}");
    }
    for name in ["w_only", "wg", "wt", ".Lt"] {
        assert_eq!(sym(name), None, "{name}");
    }
}

#[cfg(feature = "compression")]
#[test]
fn compressed_debug_sections_keep_original_relocation_offsets() {
    use qld::debug::compress::Codec;
    use rsasm::assembler::{Assembler, DebugCompression, Options};
    let src = concat!(
        ".text\nf: ret\n",
        ".section .debug_test,\"\"\n.p2align 5\n.zero 1024\n.long f\n",
        ".section .debug_tiny,\"\"\n.byte 1, 2, 3\n",
        ".section .debug_alloc,\"a\"\n.zero 1024\n",
        ".section .debug_nobits,\"\",@nobits\n.zero 1024\n"
    );
    for mode in [
        DebugCompression::Zlib,
        DebugCompression::ZlibGnu,
        DebugCompression::Zstd,
    ] {
        let mut asm = Assembler::new(
            rsasm::arch::lookup("x86-64").unwrap(),
            Options::new().with_debug_compression(mode),
        );
        asm.assemble_str("test.s", src);
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        let b = output::elf::build(&asm).unwrap();
        let secs = sections_of(&b);
        assert!(secs.contains(&(".debug_tiny".into(), 1, 0, 3)));
        assert!(secs.contains(&(".debug_alloc".into(), 1, 2, 1024)));
        assert!(secs.contains(&(".debug_nobits".into(), 8, 0, 1024)));
        let sh = |name: &str| {
            let index = secs.iter().position(|s| s.0 == name).unwrap();
            u64at(&b, 0x28) as usize + index * 64
        };
        let data = |off| {
            let start = u64at(&b, off + 24) as usize;
            &b[start..start + u64at(&b, off + 32) as usize]
        };
        let legacy = mode == DebugCompression::ZlibGnu;
        let name = if legacy {
            ".zdebug_test"
        } else {
            ".debug_test"
        };
        let header = sh(name);
        let bytes = data(header);
        assert!(bytes.len() < 1024);
        let zstd = mode == DebugCompression::Zstd;
        let stream = if legacy {
            assert_eq!(u64at(&b, header + 8), 0);
            assert_eq!(u64at(&b, header + 48), 1);
            assert_eq!(&bytes[..4], b"ZLIB");
            assert_eq!(&bytes[4..12], &1028u64.to_be_bytes());
            &bytes[12..]
        } else {
            assert_eq!(u64at(&b, header + 8), 0x800);
            assert_eq!(u64at(&b, header + 48), 8);
            assert_eq!(u32at(bytes, 0), if zstd { 2 } else { 1 });
            assert_eq!(u32at(bytes, 4), 0);
            assert_eq!(u64at(bytes, 8), 1028);
            assert_eq!(u64at(bytes, 16), 32);
            &bytes[24..]
        };
        let codec = if zstd { Codec::Zstd } else { Codec::Zlib };
        let mut decoded = vec![0; 1028];
        codec.decompress_into(stream, &mut decoded).unwrap();
        assert_eq!(decoded, section(&asm, ".debug_test"));
        let rela = data(sh(&format!(".rela{name}")));
        assert_eq!(u64at(rela, 0), 1024);
    }
}

#[cfg(feature = "compression")]
#[test]
fn compressed_elf32_uses_an_elf32_header_and_preserves_rel_addends() {
    use rsasm::assembler::{Assembler, DebugCompression, Options};
    let mut asm = Assembler::new(
        rsasm::arch::lookup("i386").unwrap(),
        Options::new().with_debug_compression(DebugCompression::Zlib),
    );
    asm.assemble_str(
        "test.s",
        ".section .debug_test,\"\"\n.p2align 3\n.zero 512\n.long ext + 12\n",
    );
    assert!(asm.finish());
    let b = output::elf::build(&asm).unwrap();
    let headers = sections_of32(&b);
    let i = headers.iter().position(|s| s.0 == ".debug_test").unwrap();
    let sh = u32at(&b, 0x20) as usize + 40 * i;
    let start = u32at(&b, sh + 16) as usize;
    assert_eq!(u32at(&b, sh + 32), 4);
    let data = &b[start..start + headers[i].3 as usize];
    assert_eq!(u32at(data, 0), 1);
    assert_eq!(u32at(data, 4), 516);
    assert_eq!(u32at(data, 8), 8);
    let mut decoded = [0u8; 516];
    qld::debug::compress::Codec::Zlib
        .decompress_into(&data[12..], &mut decoded)
        .unwrap();
    assert_eq!(&decoded[512..], &12u32.to_le_bytes());
}

#[test]
fn unavailable_debug_compression_is_diagnosed() {
    use rsasm::assembler::{Assembler, DebugCompression, Options};
    let mut options = Options::new().with_debug_compression(DebugCompression::Zstd);
    if cfg!(feature = "compression") {
        options = options.with_format(output::Format::Coff);
    }
    let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
    asm.assemble_str("test.s", "nop\n");
    assert!(!asm.finish());
    assert!(
        asm.diags
            .render(&asm.sm, false)
            .contains("debug compression requires")
    );
}

#[test]
fn elf_retention_exclusion_and_numeric_section_flags() {
    let b = elf(concat!(
        ".section .keep,\"aR\"\n.byte 1\n",
        ".section .keep,\"a\"\n.byte 2\n",
        ".section .keep,\"aR\"\n.byte 3\n",
        ".section .drop,\"e\"\n.byte 4\n",
        ".section .numeric,\"0x2\"\n.byte 5\n",
        ".section .mixed,\"a0x4\"\n.byte 6\n",
        ".section .more,\"+w\"\n.byte 7\n",
        ".section .less,\"-x\"\n.byte 8\n",
        ".section .bind,\"ad\",@progbits,17\n",
    ));
    let secs = sections_of(&b);
    assert_eq!(b[7], 3, "ELFOSABI_GNU");
    for (name, flags, size) in [
        (".keep", 0x200002, 2),
        (".keep", 2, 1),
        (".drop", 0x8000_0000, 1),
        (".numeric", 2, 1),
        (".mixed", 6, 1),
        (".more", 7, 1),
        (".less", 3, 1),
        (".bind", 0x0100_0002, 0),
    ] {
        assert!(
            secs.contains(&(name.to_string(), 1, flags, size)),
            "{name}: {secs:?}"
        );
    }
    let sh = u64at(&b, 40) as usize + 64 * secs.iter().position(|s| s.0 == ".bind").unwrap();
    assert_eq!(u32at(&b, sh + 44), 17);
    assert!(errors(".section .bad,\"aB\"").contains("unknown ELF section flag"));
    assert!(errors(".section .bad,\"0x\"").contains("invalid numeric"));
    assert!(errors(".section .bad,\"d\"").contains("allocatable"));
}

#[test]
fn amd64_large_data_uses_psabi_table_4_4() {
    let b = elf(concat!(
        ".section .lbss,\"aw\"\n.zero 70000\n",
        ".section .ldata.data,\"aw\"\n",
        ".section .lrodata,\"a\"\n",
        ".section .ltext\n",
        ".section .custom,\"al\"\n",
        ".section .lbssuffix\n",
    ));
    let secs = sections_of(&b);
    assert!(b.len() < 70000, ".lbss must occupy no space in the file");
    for (name, ty, flags, size) in [
        (".lbss", 8, 0x1000_0003, 70000),
        (".ldata.data", 1, 0x1000_0003, 0),
        (".lrodata", 1, 0x1000_0002, 0),
        (".ltext", 1, 0x1000_0006, 0),
        (".custom", 1, 0x1000_0002, 0),
        (".lbssuffix", 1, 0, 0),
    ] {
        assert!(
            secs.contains(&(name.to_string(), ty, flags, size)),
            "{name}: {secs:?}"
        );
    }
}

#[test]
fn elf_link_order_tracks_forward_labels_sections_and_unique_ids() {
    let b = elf(concat!(
        ".section .meta,\"ao\",@progbits,.Lsecond\n.byte 1\n",
        ".section .text,\"ax\",@progbits,unique,0\nret\n",
        ".section .meta,\"ao\",@progbits,.text\n.byte 2\n",
        ".section .text,\"ax\",@progbits,unique,4294967295\n.Lsecond: ret\n",
        ".section .text,\"ax\",@progbits,unique,0\nret\n",
        ".section .meta,\"ao\",@progbits,0\n.byte 3\n",
        ".section .table,\"aE\",@progbits,8\n",
        ".section .chars,\"aS\",2\n",
        ".section .ascii,\"aS\"\n",
    ));
    let secs = sections_of(&b);
    let header = |i| u64at(&b, 40) as usize + i * 64;
    let targets: Vec<_> = secs
        .iter()
        .enumerate()
        .filter(|(_, s)| s.0 == ".meta")
        .map(|(i, s)| {
            assert_eq!(s.2, 0x82);
            let target = u32at(&b, header(i) + 40) as usize;
            (secs[target].0.as_str(), secs[target].3)
        })
        .collect();
    assert_eq!(targets, [(".text", 1), (".text", 2), ("", 0)]);
    for (name, size) in [(".table", 8), (".chars", 2), (".ascii", 1)] {
        let i = secs.iter().position(|s| s.0 == name).unwrap();
        assert_eq!(u64at(&b, header(i) + 56), size);
    }
    assert!(errors(".section .a,\"ao\",@progbits,nothing").contains("link-order target"));
    assert!(errors(".section .a,\"ao\",@progbits").contains("link-order target"));
    for id in ["-1", "4294967296"] {
        assert!(errors(&format!(".section .x,\"a\",@progbits,unique,{id}")).contains("section ID"));
    }
}

#[test]
fn elf_attached_and_inherited_groups_include_relocations() {
    let b = elf(concat!(
        ".section .side,\"a\"\n.attach_to_group one\n.byte 0\n",
        ".section .text.one,\"axG\",@progbits,one,comdat\n.weak one\none: ret\n",
        ".section .meta,\"a?\",@progbits\n.quad one\n",
        ".section .more,\"+\"\n.byte 0\n",
        ".section .side\n.byte 1\n",
    ));
    let secs = sections_of(&b);
    let i = secs.iter().position(|s| s.1 == 17).unwrap();
    let group = u64at(&b, u64at(&b, 40) as usize + i * 64 + 24) as usize;
    assert_eq!(u32at(&b, group), 1, "GRP_COMDAT");
    assert_eq!(secs[i].3, 24);
    let members: Vec<_> = (1..6)
        .map(|n| {
            let entry = &secs[u32at(&b, group + 4 * n) as usize];
            assert_ne!(entry.2 & 0x200, 0);
            entry.0.as_str()
        })
        .collect();
    assert_eq!(
        members,
        [".side", ".text.one", ".meta", ".more", ".rela.meta"]
    );
    assert!(errors(".section .bad,\"G?\",@progbits,foo").contains("cannot be combined"));
}

#[test]
fn quoted_gas_symbols_keep_punctuation_in_elf_names_and_expressions() {
    let source = r#"
      .globl "foo.arch_core-avx2.0"
      .type "foo.arch_core-avx2.0", @function
    "foo.arch_core-avx2.0":
      call "another-name"@PLT
      ret
      .size "foo.arch_core-avx2.0", .-"foo.arch_core-avx2.0"
      "a constant" = 8
      .quad "a constant"
      .ascii "a constant"
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let syms = symbols_of(&output::elf::build(&asm).unwrap());
    assert!(
        syms.iter()
            .any(|s| s.0 == "foo.arch_core-avx2.0" && s.1 == 0x12 && s.4 == 6)
    );
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!(
        asm.display_name(asm.relocs[0].symbol.unwrap()),
        "another-name"
    );
    assert_eq!(asm.relocs[0].kind, 4);
    let data = section(&asm, ".text");
    assert_eq!(&data[6..14], &8u64.to_le_bytes());
    assert_eq!(&data[14..], b"a constant");
    for src in [r#".globl """#, r#".long "x\0y""#, r#""\xff":"#] {
        assert!(errors(src).contains("symbol name"), "{src}");
    }
}

#[test]
fn att_dollar_prefixes_distinguish_symbols_and_immediates() {
    let source = r#"
      .globl $quux
      .type $quux, @function
    $quux:
      mov $1,%eax
      leaq ($a)(%rip), %rax
      mov $$quux,%edx
      .size $quux, .-$quux
      .long $001, $1
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let syms = symbols_of(&output::elf::build(&asm).unwrap());
    assert!(syms.iter().any(|s| s.0 == "$quux" && s.4 == 17));
    let names: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| asm.display_name(r.symbol.unwrap()))
        .collect();
    assert_eq!(names, ["$a", "$quux", "$001", "$1"]);
    assert_eq!(&section(&asm, ".text")[..5], &[0xb8, 1, 0, 0, 0]);
}

#[test]
fn register_assignments_are_local_and_resolved_at_each_use() {
    let source = r#"
        mem = (%rdi)
        .set destination, %edx
        .equ other, destination
        .set destination, %ecx
        mov mem,%rsi
        mov 8(mem),other
        .ifdef other
        mov destination,%eax
        .endif
        .intel_syntax noprefix
        indexreg = r8
        mov other, DWORD PTR [mem+indexreg*4]
        .att_syntax
        mov (mem,indexreg,4),destination
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        section(&asm, ".text"),
        text(
            "mov %rdi,%rsi\nmov 8(%rdi),%edx\nmov %ecx,%eax\nmov (%rdi,%r8,4),%edx\nmov (%rdi,%r8,4),%ecx"
        )
    );
    let syms = symbols_of(&output::elf::build(&asm).unwrap());
    for name in ["mem", "other", "destination", "indexreg"] {
        assert!(!syms.iter().any(|s| s.0 == name));
    }
    assert_eq!(
        text("a = 7\n.byte a\na = %eax\nmov a,%edx\na=5\n.byte a"),
        [7, 0x89, 0xc2, 5]
    );
    assert!(errors(".globl a\na = %rax").contains("remain local"));
    assert!(errors("a = %rax\n.weak a").contains("remain local"));
    assert!(errors(".equiv a,%rax\na = %ecx").contains("already defined"));
    assert!(errors("a = %rax\n.long a").contains("register alias"));
}

#[test]
fn x86_bracketed_assignments_respect_the_active_register_prefix() {
    let source = r#"
        .intel_syntax noprefix
        ptr = [rdi]
        .equ dest, [[ecx]]
        mov dest, [ptr+4]
        .intel_syntax
        mem = [rdi]
        .set src, [%rsi]
        .att_syntax
        mov src,%rax
        mov mem,%rbx
        .byte [1+2]*[3+4]
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        section(&asm, ".text"),
        [
            0x8b, 0x4f, 4, 0x48, 0x89, 0xf0, 0x48, 0x8b, 0x1c, 0x25, 0, 0, 0, 0, 21
        ]
    );
    assert_eq!(asm.relocs.len(), 1);
    let r = &asm.relocs[0];
    assert_eq!(asm.display_name(r.symbol.unwrap()), "rdi");
    assert_eq!((r.kind, r.offset, r.addend), (11, 10, 0));
    assert!(errors(".intel_syntax noprefix\nptr=[rdi+4]").contains("invalid use of register"));
    assert!(errors(".set x,[4)").contains("expected `]`"));
    assert!(errors("ptr=[%rdi)").contains("expression"));
}

#[test]
fn local_symbol_options_keep_labels_and_strip_only_local_constants() {
    use rsasm::assembler::{Assembler, Options};
    let options = Options::new()
        .with_keep_locals(true)
        .with_strip_local_absolute(true)
        .with_elf_stt_common(true);
    let mut asm = Assembler::new(rsasm::arch::lookup("x86-64").unwrap(), options);
    asm.assemble_str("names.s", ".Lpos: nop\n1: nop\n.Lconst = 9\nlocal = 5\n.globl export\nexport=7\n.comm block,4\n.tls_common tls,8\n.addrsig\n.addrsig_sym .Lpos");
    assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
    let syms = symbols_of(&output::elf::build(&asm).unwrap());
    for name in [".Lconst", "local"] {
        assert!(!syms.iter().any(|s| s.0 == name));
    }
    for (name, ty) in [
        (".Lpos", 0),
        ("export", 0x10),
        ("block", 0x15),
        ("tls", 0x16),
    ] {
        assert!(syms.iter().any(|s| s.0 == name && s.1 == ty), "{syms:?}");
    }
    assert!(!syms.iter().any(|s| s.0.contains(".Ltmp")));
}

#[test]
fn x86_large_common_keeps_tentative_definitions_distinct_from_local_storage() {
    let b = elf(concat!(
        ".largecomm world,4294967297,32\n",
        ".local a, scratch\n.section .lbss,\"aw\"\n",
        ".largecomm a,1\n.largecomm scratch,1073741823,32\n",
        ".text\n.quad scratch,world\n",
    ));
    let sections = sections_of(&b);
    let i = sections.iter().position(|s| s.0 == ".lbss").unwrap();
    assert_eq!(
        sections[i],
        (".lbss".into(), 8, 0x1000_0003, 32 + 1073741823)
    );
    assert!(b.len() < 4096);
    let syms = symbols_of(&b);
    assert!(syms.contains(&("world".into(), 0x11, 0xff02, 32, 4294967297)));
    assert!(syms.contains(&("a".into(), 1, i as u16, 0, 1)));
    assert!(syms.contains(&("scratch".into(), 1, i as u16, 32, 1073741823)));
}

#[test]
fn large_common_redeclarations_and_32_bit_fallback() {
    let b = elf(concat!(
        ".comm a,8\n.largecomm a,8,16\n",
        ".largecomm b,8\n.comm b,8,4\n",
        ".code32\n.largecomm c,8\n",
    ));
    let syms = symbols_of(&b);
    assert!(syms.contains(&("a".into(), 0x11, 0xff02, 16, 8)));
    assert!(syms.contains(&("b".into(), 0x11, 0xfff2, 4, 8)));
    assert!(syms.contains(&("c".into(), 0x11, 0xfff2, 8, 8)));
    assert!(errors(".weak a\n.largecomm a,4").contains("both weak and common"));
    assert!(errors(".local a\n.largecomm a,4,3").contains("power of two"));
}

#[test]
fn elf_control_of_local_relocation_targets_preserves_rel_and_rela_addends() {
    use rsasm::assembler::{Assembler, Options, RelocSectionSym::*};
    use rsasm::symbol::SymType;
    for arch in ["i386", "x86-64", "x32"] {
        for (mode, offsets, converted) in [
            (All, [5, 6, 7], [true, true, true]),
            (Internal, [3, 6, 7], [false, true, true]),
            (None, [3, 3, 3], [false, false, false]),
        ] {
            let mut asm = Assembler::new(
                rsasm::arch::lookup(arch).unwrap(),
                Options::new().with_reloc_section_sym(mode),
            );
            asm.assemble_str("test.s", ".text\n.zero 2\nalpha: .byte 1\n.Lbeta: .byte 1\n1: .byte 1\n.data\n.long alpha+3,.Lbeta+3,1b+3\n");
            assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
            assert_eq!(asm.relocs.len(), 3);
            let data = section(&asm, ".data");
            for (i, r) in asm.relocs.iter().enumerate() {
                assert_eq!(r.addend, offsets[i]);
                assert_eq!(
                    asm.symbols.get(r.symbol.unwrap()).ty == SymType::Section,
                    converted[i]
                );
                assert_eq!(
                    u32at(&data, i * 4),
                    if arch == "i386" { offsets[i] as u32 } else { 0 }
                );
            }
            let b = output::elf::build(&asm).unwrap();
            assert_eq!(b.windows(7).any(|w| w == b".Lbeta\0"), mode == None);
        }
    }
}
