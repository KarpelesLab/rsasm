//! GNU .reloc is a low-level request for an ELF relocation record.
#![cfg(feature = "x86")]
mod common;
use common::*;

#[test]
fn absolute_locations_require_an_explicit_destination() {
    for offset in [".", "0", "here"] {
        let src = format!(".long 0\n.struct\nhere:\n.reloc {offset},R_X86_64_32,target");
        assert!(errors(&src).contains("absolute section"));
    }
    let asm = assemble(".struct 3\n.reloc field,R_X86_64_32,target+.\n.data\nfield: .long 0");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(asm.relocs.len(), 1);
    let r = &asm.relocs[0];
    assert_eq!(asm.interner.get(asm.section(r.section).name), ".data");
    assert_eq!((r.offset, r.addend), (0, 3));
}

#[test]
fn positions_are_evaluated_after_relaxation_without_writing_any_field() {
    let source = r#"
        .reloc field, R_X86_64_PC32, target-4
        jmp end
        .space 130
    end:
        .reloc .+2, BFD_RELOC_32, 33
        .quad 0x1122334455667788
        .data
    field:
        .long 42
    "#;
    let asm = assemble(source);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(asm.relocs.len(), 2);
    let at = |name: &str| {
        asm.relocs
            .iter()
            .find(|r| asm.interner.get(asm.section(r.section).name) == name)
            .unwrap()
    };
    let data = at(".data");
    assert_eq!((data.offset, data.kind, data.addend), (0, 2, -4));
    assert_eq!(asm.display_name(data.symbol.unwrap()), "target");
    assert_eq!(section(&asm, ".data"), 42i32.to_le_bytes());
    let text = at(".text");
    assert_eq!((text.offset, text.kind, text.addend), (137, 10, 33));
    assert!(text.symbol.is_none());
    assert_eq!(
        &section(&asm, ".text")[135..],
        &0x1122334455667788u64.to_le_bytes()
    );
    rsasm::output::elf::build(&asm).unwrap();
}

#[test]
fn explicit_relocations_preserve_names_and_order_at_the_same_offset() {
    let asm = assemble(
        ".byte 10\n.Ltmp:\nlocal: .quad 0\n.reloc 1,R_X86_64_64,local+3\n.reloc 1,R_X86_64_32,.Ltmp\n.reloc ., BFD_RELOC_NONE",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    assert_eq!(relocs, [(1, 1, 3), (1, 10, 1), (9, 0, 0)]);
    assert_eq!(asm.display_name(asm.relocs[0].symbol.unwrap()), "local");
    assert_eq!(asm.relocs[1].symbol, asm.sections[0].sym);
    assert!(asm.relocs[2].symbol.is_none());
}

#[test]
fn architecture_and_object_format_determine_the_relocation_namespace() {
    for (target, name, number) in [
        ("i386", "R_386_GOT32X", 43),
        ("x86-64", "R_X86_64_REX_GOTPCRELX", 42),
        ("x32", "R_X86_64_PLT32", 4),
        #[cfg(feature = "riscv")]
        ("riscv64", "R_RISCV_SET_ULEB128", 60),
        #[cfg(feature = "riscv")]
        ("riscv32", "R_RISCV_RELAX", 51),
        #[cfg(feature = "aarch64")]
        ("aarch64", "R_AARCH64_CALL26", 283),
        #[cfg(feature = "aarch64")]
        ("aarch64", "R_AARCH64_LD64_GOT_LO12_NC", 312),
        #[cfg(feature = "powerpc")]
        ("powerpc", "BFD_RELOC_32", 1),
    ] {
        let asm = assemble_for(target, &format!(".long 0\n.reloc 0,{name},foo"));
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(asm.relocs[0].kind, number, "{name}");
        rsasm::output::elf::build(&asm).unwrap();
    }
    assert!(errors(".long 0\n.reloc 0,R_386_32,foo").contains("unknown relocation"));
    assert!(
        errors_for("i386", ".long 0\n.reloc 0,R_386_PC32,x+1").contains("addend in the section")
    );
    assert!(errors_for("x32", ".quad 0\n.reloc 0,R_X86_64_GOT64,x").contains("x32"));
    assert!(
        assemble_flat(".reloc 0,R_X86_64_NONE", 0)
            .diags
            .has_errors()
    );
}

#[test]
fn size_relocations_keep_temporary_symbol_identity() {
    let asm = assemble(".long 0\n.Ls: .byte 1,2\n.size .Ls, .-.Ls\n.reloc 0,R_X86_64_SIZE32,.Ls");
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(asm.relocs[0].kind, 32);
    assert_eq!(asm.display_name(asm.relocs[0].symbol.unwrap()), ".Ls");
    assert_eq!(asm.relocs[0].addend, 0);
}

#[test]
fn invalid_explicit_relocations_are_diagnosed() {
    for src in [
        ".long 0\n.reloc 1,R_X86_64_32,foo",
        ".reloc -1,R_X86_64_NONE",
        ".reloc 0,R_X86_64_64,x",
        ".reloc 1,BFD_RELOC_NONE",
    ] {
        assert!(errors(src).contains("outside section"), "{src}");
    }
    assert!(errors(".reloc undef,R_X86_64_NONE").contains("defined section"));
    assert!(errors(".reloc 0,R_X86_64_NONE,foo-bar").contains("symbol plus addend"));
    assert!(errors(".reloc 0,R_X86_64_NONE,foo@GOT").contains("symbol plus addend"));
}
