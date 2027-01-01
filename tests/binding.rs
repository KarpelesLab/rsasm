//! Which references a symbol's binding leaves to the linker, what the
//! relocations name, and the alignment sections start with.
//!
//! Every expectation was read from the reference for the target — GNU as
//! 2.47 (or the host's, for x86) or llvm-mc 22, whichever its harness
//! checks — with `llvm-readobj`. The corpora behind them are the
//! `*-relocs.txt` files of tools/gas-diff, tools/mc-diff and tools/xas-diff.

// Each backend's test uses the helpers only when its feature is on.
#![allow(dead_code)]

mod common;
use common::*;

use rsasm::assembler::Assembler;

/// The relocations as (offset, type, symbol, addend), by offset. A symbol
/// is named as `display_name` shows it, so a section symbol is its section.
fn relocs(asm: &Assembler) -> Vec<(u64, u32, String, i64)> {
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let mut v: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| {
            let name = r.symbol.map_or_else(String::new, |s| asm.display_name(s));
            (r.offset, r.kind, name, r.addend)
        })
        .collect();
    v.sort_by_key(|r| r.0);
    v
}

fn reloc(offset: u64, kind: u32, symbol: &str, addend: i64) -> (u64, u32, String, i64) {
    (offset, kind, symbol.to_string(), addend)
}

fn align(asm: &Assembler, name: &str) -> u64 {
    asm.sections
        .iter()
        .find(|s| asm.interner.get(s.name) == name)
        .unwrap_or_else(|| panic!("no section named `{name}`"))
        .align
}

#[cfg(feature = "x86")]
#[test]
fn mergeable_literal_relocations_keep_the_entry_and_addend_separate() {
    let asm = assemble(corpus_case(
        include_str!("../tools/gas-diff/x86-64-relocs.txt"),
        "references to mergeable literals keep the PC bias separate",
    ));
    // A linker can move each SHF_MERGE entry independently. In particular
    // the -4 bias in the first LEA is not an offset into the string table.
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(3, 2, ".Lfirst", -4),
            reloc(10, 2, ".Lnext", -3),
            reloc(17, 2, ".Lvalue", -4),
            reloc(22, 4, "helper", -4),
            reloc(26, 2, ".Lnext", 0),
            reloc(30, 1, ".rodata.str1.1", 6),
            reloc(38, 1, ".Lnext", 1),
        ]
    );
}

#[cfg(feature = "x86")]
#[test]
fn full_width_relocation_addends_keep_the_local_and_pc_offsets() {
    let src = corpus_case(
        include_str!("../tools/gas-diff/x86-64-relocs.txt"),
        "full-width addends after local-section and PC-relative folding",
    );
    let asm = assemble(src);
    // Adding the section offset (4) to i64::MAX sets the high bit.
    // For PC64, the field can also be past the subtracted label.
    let top = i64::MIN;
    assert_eq!(
        relocs(&asm),
        [
            reloc(8, 1, ".text", top + 3),
            reloc(16, 1, ".data", top + 3),
            reloc(24, 24, ".text", top + 23),
            reloc(32, 24, ".text", top + 3),
            reloc(40, 24, "ext", top + 35),
        ]
    );

    // i386 REL stores the low 32 bits of each value in the data itself.
    let asm = assemble_for("i386", &src.replace(".quad", ".long"));
    assert_eq!(relocs(&asm).len(), 5);
    let data = section(&asm, ".data");
    let fields =
        [8, 12, 16, 20, 24].map(|i| u32::from_le_bytes(data[i..i + 4].try_into().unwrap()));
    assert_eq!(fields, [3, 3, 15, 3, 19]);
}

#[cfg(feature = "x86")]
#[test]
fn gas_space_relocates_each_symbolic_fill_byte() {
    for (arch, kind, addend, byte) in [("x86-64", 14, 1, 0), ("i386", 22, 1, 1)] {
        let asm = assemble_for(arch, ".byte 7\n.space 3,missing+1");
        assert_eq!(
            relocs(&asm),
            (1..=3)
                .map(|off| reloc(off, kind, "missing", addend))
                .collect::<Vec<_>>()
        );
        assert_eq!(section(&asm, ".text"), [7, byte, byte, byte]);
    }
}

#[cfg(feature = "x86")]
#[test]
fn gas_relocations_keep_the_addend_from_the_time_of_use() {
    let asm = assemble(".set n,1\n.long target+n\n.set n,3\ntarget: ret");
    assert_eq!(relocs(&asm), vec![reloc(0, 10, ".text", 5)]);
    let asm = assemble(".set a,target\n.long a\n.set a,a+1\n.long a\ntarget: ret");
    assert_eq!(
        relocs(&asm),
        vec![reloc(0, 10, ".text", 8), reloc(4, 10, ".text", 9)]
    );
    let asm = assemble("a=ext\n.long a\na=a+2\n.long a");
    assert_eq!(
        relocs(&asm),
        vec![reloc(0, 10, "ext", 0), reloc(4, 10, "ext", 2)]
    );
    assert_eq!(text(".byte n\n.set n,1\n.set n,2\n.byte n"), [1, 2]);
    for assignment in [".set a,", "a="] {
        let asm = assemble(&format!(
            "{assignment}target\n.rept 128\n{assignment}a+1\n.endr\n.long a\ntarget: ret"
        ));
        assert_eq!(relocs(&asm), vec![reloc(0, 10, ".text", 132)]);
    }
}

#[cfg(feature = "x86")]
#[test]
fn x86_64_leaves_preemptible_symbols_to_the_linker_as_gnu_as_does() {
    // A call or a RIP-relative load of a global or weak symbol is relocated;
    // a jump GNU as relaxes is resolved for a global symbol but not for a
    // weak one; a local alias of a global symbol is resolved. A difference
    // in one section folds whatever the binding.
    let asm = assemble_for(
        "x86-64",
        "        .globl  glob
        .weak   weak
        .set    alias, glob
        call    local
        call    glob
        call    weak
        call    alias
        jmp     glob
        jz      weak
        lea     glob(%rip), %rax
        call    other
        call    ext
        .long   alias
        .long   local - ., glob - ., weak - .
local:  ret
glob:   ret
weak:   ret
        .section .text.other,\"ax\"
other:  ret
",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(6, 4, "glob", -4),
            reloc(11, 4, "weak", -4),
            reloc(24, 4, "weak", -4),
            reloc(31, 2, "glob", -4),
            // A call to a local label is PC32, not PLT32.
            reloc(36, 2, ".text.other", -4),
            reloc(41, 4, "ext", -4),
            reloc(45, 10, ".text", 62),
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "e8 38 00 00 00 e8 00 00 00 00 e8 00 00 00 00 e8 2a 00 00 00 eb 28 0f 84 00 00 00 00 \
         48 8d 05 00 00 00 00 e8 00 00 00 00 e8 00 00 00 00 00 00 00 00 0c 00 00 00 09 00 00 \
         00 06 00 00 00 c3 c3 c3"
    );
}

#[cfg(feature = "x86")]
#[test]
fn local_ifunc_references_name_the_function_even_in_its_own_section() {
    let asm = assemble_for(
        "x86-64",
        "call pick\njmp pick\n\
        .type resolver,@function\nresolver: ret\n.size resolver,.-resolver\n\
        .type pick,@gnu_indirect_function\n.set pick,resolver\n\
        call pick\ncall pick@PLT\nje pick\nlea pick(%rip),%rax\n.long pick-.\n.quad pick\n",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(1, 4, "pick", -4),
            reloc(6, 2, "pick", -4),
            reloc(12, 2, "pick", -4),
            reloc(17, 4, "pick", -4),
            reloc(23, 2, "pick", -4),
            reloc(30, 2, "pick", -4),
            reloc(34, 2, "pick", 0),
            reloc(38, 1, "pick", 0),
        ]
    );
    let src = ".type pick,@gnu_indirect_function\npick: ret\n";
    assert!(errors(&format!("{src}.long .-pick")).contains("indirect function"));
    assert!(errors(&format!("{src}.long pick@TPOFF")).contains("thread-local"));
    // Resolving the size of the resolver still uses the actual label.
    assert_eq!(
        text(&format!("{src}.size pick,.-pick\n.long pick@SIZE")),
        [0xc3, 1, 0, 0, 0]
    );
}

#[cfg(feature = "x86")]
#[test]
fn numeric_resolver_addresses_are_not_the_function_result() {
    let asm = assemble_for(
        "x86-64",
        ".type pick,@gnu_indirect_function\npick=42\ncall pick\n.quad pick\n",
    );
    assert_eq!(
        relocs(&asm),
        [reloc(1, 2, "pick", -4), reloc(5, 1, "pick", 0)]
    );
}

#[cfg(feature = "x86")]
#[test]
fn forward_weakrefs_relocate_against_the_final_target() {
    let mut src = String::from("call first0\n");
    for i in 0..128 {
        src.push_str(&format!(".weakref first{i},first{}\n", i + 1));
    }
    src.push_str(
        ".weakref first128,hook\ncall first0\n.quad first128+8\n\
                  .weakref other,here\n.globl here\nhere: call other\n",
    );
    assert_eq!(
        relocs(&assemble(&src)),
        vec![
            reloc(1, 4, "hook", -4),
            reloc(6, 4, "hook", -4),
            reloc(10, 1, "hook", 8),
            reloc(19, 4, "here", -4),
        ]
    );
}

#[cfg(feature = "x86")]
#[test]
fn versions_redirect_named_relocations_and_preserve_call_modifiers() {
    let asm = assemble(
        ".symver ext,api@VER_1\ncall ext@PLT\n.globl f,g\n\
         f: call f\n.symver f,api@@VER_2,remove\n\
         g: call g\n.symver g,alias@VER,local\n",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(1, 4, "api@VER_1", -4),
            reloc(6, 4, "api@@VER_2", -4),
            reloc(11, 4, "g", -4),
        ]
    );
}

#[cfg(feature = "arm")]
#[test]
fn a_version_separator_is_not_an_arm_comment() {
    let asm = assemble_for(
        "arm",
        ".symver ext,api@VER @ comment\n.word ext @ comment\n",
    );
    assert_eq!(relocs(&asm), vec![reloc(0, 2, "api@VER", 0)]);
}

#[cfg(feature = "x86")]
#[test]
fn a_forward_alias_of_an_indirect_function_is_relocated_by_name() {
    let src =
        ".set alias,pick\ncall alias\njmp alias\n.type pick,@gnu_indirect_function\npick: ret\n";
    let asm = assemble_for("x86-64", src);
    assert_eq!(
        relocs(&asm),
        [reloc(1, 4, "alias", -4), reloc(6, 2, "alias", -4)]
    );
}

#[cfg(feature = "aarch64")]
#[test]
fn arm64_indirect_functions_keep_branch_and_data_relocations() {
    let asm = assemble_for(
        "aarch64",
        ".type pick,%gnu_indirect_function\npick: ret\nbl pick\nb pick\n.xword pick\n",
    );
    assert_eq!(
        relocs(&asm),
        [
            reloc(4, 283, "pick", 0),
            reloc(8, 282, "pick", 0),
            reloc(12, 257, "pick", 0)
        ]
    );
}

#[cfg(feature = "mips")]
#[test]
fn mips_rejects_indirect_functions() {
    assert!(errors_for("mips", ".type pick,STT_GNU_IFUNC\n").contains("MIPS"));
}

#[cfg(feature = "x86")]
#[test]
fn x86_folds_the_size_of_a_symbol_the_file_settles_as_gnu_as_does() {
    // `@SIZE` of a symbol this file defines and does not export is a number
    // nothing can change afterwards, so it goes in the field with no
    // relocation: a weak definition and a `.size` given later count, and an
    // alias carries the size of the symbol it names -- a snapshot where that
    // symbol is already defined, so `alias` here, made before `loc` was,
    // carries nothing because it adds an offset. A global symbol, an
    // undefined one and an eight-byte field are left to the linker.
    let asm = assemble_for(
        "x86-64",
        "        .globl  glob
        .weak   weaksz
        .set    alias, loc + 4
        .long   loc@SIZE, alias@SIZE, weaksz@SIZE, late@SIZE
        .long   loc@SIZE + 8, glob@SIZE, ext@SIZE, ext@SIZE + 8
        .quad   ext@SIZE
        .data
loc:    .space  24
        .size   loc, 24
weaksz: .space  9
        .size   weaksz, 9
late:   .space  3
glob:   .space  1
        .size   glob, 1
        .size   late, 9
",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(0x14, 32, "glob", 0),
            reloc(0x18, 32, "ext", 0),
            reloc(0x1c, 32, "ext", 8),
            reloc(0x20, 33, "ext", 0),
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "18 00 00 00 00 00 00 00 09 00 00 00 09 00 00 00 20 00 00 00 00 00 00 00 00 00 00 00 \
         00 00 00 00 00 00 00 00 00 00 00 00"
    );
}

#[cfg(feature = "x86")]
#[test]
fn i386_keeps_a_size_addend_in_the_field_as_gnu_as_does() {
    // i386 is REL, so what the expression adds to `@SIZE` stays in the field
    // for the linker to add the size to; a `.lcomm` block's size is settled
    // here, and only `R_386_SIZE32` exists, so the field is four bytes.
    let asm = assemble_for(
        "i386",
        "        .globl  glob
        .lcomm  lc, 17
        .long   ext@SIZE, ext@SIZE + 8, ext@SIZE - 4
        .long   glob@SIZE, lc@SIZE
        .data
glob:   .space  1
        .size   glob, 1
",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(0, 38, "ext", 0),
            reloc(4, 38, "ext", 8),
            reloc(8, 38, "ext", -4),
            reloc(12, 38, "glob", 0),
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "00 00 00 00 08 00 00 00 fc ff ff ff 00 00 00 00 11 00 00 00"
    );
}

#[cfg(feature = "x86")]
#[test]
fn each_value_of_a_data_directive_has_its_own_location() {
    let asm = assemble_for("x86-64", ".data\n.long 0\n.long ., ., .\n.quad . - 8, .\n");
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(4, 10, ".data", 4),
            reloc(8, 10, ".data", 8),
            reloc(12, 10, ".data", 12),
            reloc(16, 1, ".data", 8),
            reloc(24, 1, ".data", 24),
        ]
    );
}

#[cfg(feature = "x86")]
#[test]
fn an_undefined_symbol_is_global_in_the_object() {
    // GNU as writes `ext` as `GLOBAL UND` without a `.globl`; a local
    // undefined symbol is one GNU ld refuses to link.
    let asm = assemble_for("x86-64", "call ext\n");
    let b = rsasm::output::elf::build(&asm).expect("ELF output");
    let (symbols, first_global) = elf64_symbols(&b);
    let (index, bind) = symbols
        .iter()
        .enumerate()
        .find_map(|(i, (name, bind))| (name == "ext").then_some((i, *bind)))
        .expect("`ext` is in the symbol table");
    assert_eq!(bind, 1, "STB_GLOBAL");
    assert!(index >= first_global, "globals follow the locals");
}

/// The symbol table of a little-endian ELF64 object as (name, binding), and
/// the index of its first global.
#[cfg(feature = "x86")]
fn elf64_symbols(b: &[u8]) -> (Vec<(String, u8)>, usize) {
    let u16at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as usize;
    let u32at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let u64at = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
    let (shoff, shnum) = (u64at(0x28), u16at(0x3c));
    let sh = (0..shnum)
        .map(|i| shoff + i * 64)
        .find(|&h| u32at(h + 4) == 2)
        .expect("a symbol table");
    let strtab = shoff + u32at(sh + 0x28) * 64;
    let (strings, off, size) = (u64at(strtab + 0x18), u64at(sh + 0x18), u64at(sh + 0x20));
    let symbols = (0..size / 24)
        .map(|i| {
            let s = off + i * 24;
            let name = strings + u32at(s);
            let end = name + b[name..].iter().position(|&c| c == 0).unwrap();
            (
                String::from_utf8_lossy(&b[name..end]).into_owned(),
                b[s + 4] >> 4,
            )
        })
        .collect();
    (symbols, u32at(sh + 0x2c))
}

#[cfg(feature = "m68k")]
#[test]
fn m68k_leaves_only_weak_symbols_to_the_linker() {
    // GNU as for m68k resolves a branch to a global symbol in its section,
    // and relocates data referring to one against the section.
    let mut asm = Assembler::new(
        rsasm::arch::lookup("m68k").unwrap(),
        rsasm::assembler::Options::new().with_dialect(rsasm::lexer::Dialect::Gas),
    );
    asm.assemble_str(
        "test.s",
        "        .globl  glob
        .weak   weak
        bsr     glob
        bsr     weak
        jbsr    weak
        .long   glob, weak
glob:   rts
weak:   rts
        .data
        .byte   1
",
    );
    asm.finish();
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(6, 5, "weak", 0),
            reloc(10, 4, "weak", 0),
            reloc(14, 1, ".text", 22),
            reloc(18, 1, "weak", 0),
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "61 00 00 14 61 00 00 00 61 ff 00 00 00 00 00 00 00 00 00 00 00 00 4e 75 4e 75"
    );
    assert_eq!((align(&asm, ".text"), align(&asm, ".data")), (4, 4));
}

#[cfg(feature = "arm")]
#[test]
fn arm_resolves_branches_to_local_labels_as_gnu_as_does() {
    // GNU as, the reference for ARM objects, resolves a `bl` or `blx` to a
    // local label beside it, and relocates any branch to a global symbol.
    // (llvm-mc relocates every `bl`; see tools/mc-diff/arm-relocs.txt.)
    let asm = assemble_for(
        "arm",
        "        .globl  glob
loc:    nop
        b       loc
        bl      loc
        bleq    loc
        blx     loc
        b       glob
glob:   nop
",
    );
    // ARM objects are REL: the -8 is in the field, where GNU as puts it.
    assert_eq!(relocs(&asm), vec![reloc(20, 29, "glob", -8)]);
    assert_eq!(
        hex(&section(&asm, ".text")),
        "00 f0 20 e3 fd ff ff ea fc ff ff eb fb ff ff 0b fa ff ff fa fe ff ff ea 00 f0 20 e3"
    );
}

#[cfg(feature = "riscv")]
#[test]
fn riscv_relocates_differences_it_cannot_fold_as_pairs() {
    // Both halves of each pair name their label rather than its section and
    // an offset, as GNU as does: a linker that deletes bytes moves the labels
    // it knows and leaves an offset into a section alone. The label at the
    // `.` is the assembler's own, which llvm-mc calls `.Ltmp0` and GNU as
    // `.L0 `. The `R_RISCV_RELAX` after the call is the mark GNU as puts
    // beside a relocation a linker may rewrite; a difference gets none.
    let asm = assemble_for(
        "riscv64",
        "        .globl  glob
        .weak   uweak
base:   call    glob
        .long   ext - .
        .long   base - uweak
        .short  other - base
glob:   ret
        .data
other:  .byte   0
",
    );
    assert_eq!(
        relocs(&asm),
        vec![
            reloc(0, 19, "glob", 0),
            reloc(0, 51, "", 0),
            reloc(8, 35, "ext", 0),
            reloc(8, 39, ".L(anonymous)", 0),
            reloc(12, 35, "base", 0),
            reloc(12, 39, "uweak", 0),
            reloc(16, 34, "other", 0),
            reloc(16, 38, "base", 0),
        ]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "97 00 00 00 e7 80 00 00 00 00 00 00 00 00 00 00 00 00 82 80"
    );
}

#[cfg(feature = "v850")]
#[test]
fn v850_writes_the_section_offset_into_a_relocated_branch_as_gnu_as_does() {
    let asm = assemble_for(
        "v850",
        "        .globl  glob
        .weak   weak
        nop
        jarl    glob, lp
        jarl    weak, lp
glob:   nop
weak:   nop
",
    );
    assert_eq!(
        relocs(&asm),
        vec![reloc(2, 70, "glob", 0), reloc(6, 70, "weak", 0)]
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "00 00 bf ff fe ff 80 ff 00 00 00 00 00 00"
    );
}

/// Sections as the references align them before anything asks for more.
#[test]
fn sections_start_with_the_references_alignment() {
    let src = "        .text
        .byte   1
        .data
        .byte   2
        .bss
        .space  1
        .section .rodata
        .byte   3
        .section .text.hot,\"ax\"
        .byte   4
";
    // .text, .data, .bss, .rodata, .text.hot
    #[allow(unused_mut)]
    let mut cases: Vec<(&str, [u64; 5])> = Vec::new();
    #[cfg(feature = "x86")]
    cases.push(("x86-64", [1, 1, 1, 1, 1]));
    #[cfg(feature = "aarch64")]
    cases.push(("aarch64", [4, 1, 1, 1, 4]));
    #[cfg(feature = "arm")]
    // GNU as: only an instruction aligns an ARM section.
    cases.push(("arm", [1, 1, 1, 1, 1]));
    #[cfg(feature = "riscv")]
    cases.push(("riscv64", [2, 1, 1, 1, 1]));
    #[cfg(feature = "powerpc")]
    cases.push(("powerpc", [4, 1, 1, 1, 1]));
    #[cfg(feature = "mips")]
    cases.push(("mips", [16, 16, 16, 1, 1]));
    #[cfg(feature = "sparc")]
    cases.push(("sparc", [4, 1, 1, 1, 1]));
    for (arch, want) in cases {
        let asm = assemble_for(arch, src);
        let got = [".text", ".data", ".bss", ".rodata", ".text.hot"].map(|s| align(&asm, s));
        assert_eq!(got, want, "{arch}");
    }
}
