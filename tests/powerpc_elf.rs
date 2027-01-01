//! Relocations checked against powerpc64-linux-gnu-as 2.47 with -a32,
//! -a64 -mpower10, or -a64 -mpower10 -mlittle for powerpc64le.
#![cfg(feature = "powerpc")]

mod common;
use common::*;

fn relocations(arch: &str, src: &str) -> Vec<(u64, u32, i64)> {
    let asm = assemble_for(arch, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm.relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect()
}

#[test]
fn small_data_and_negated_addresses() {
    // Only SDA21 also patches RA, so its offset points at the opcode.
    let src = "lwz 3,x@sda21+4(0)
               lwz 4,x@sdarel(13)
               lwz 5,x@sda2rel(2)
               lwz 6,x@sdai16(13)
               lwz 7,x@sda2i16(2)
               addi 8,0,x@sda21
               addi 9,2,x@relsda
               addi 10,2,x@naddr16
               addi 11,2,x@naddr@l
               lis 12,x@naddr@h
               lis 13,x@naddr@ha\n";
    let expected = vec![
        (0, 109, 4),
        (6, 32, 0),
        (10, 108, 0),
        (14, 106, 0),
        (18, 107, 0),
        (20, 109, 0),
        (26, 116, 0),
        (30, 102, 0),
        (34, 103, 0),
        (38, 104, 0),
        (42, 105, 0),
    ];
    assert_eq!(relocations("ppc603", src), expected);
    assert_eq!(relocations("e500", src), expected);
    assert_eq!(
        text_for("powerpc", "lwz 3,x@sda21(13)\n"),
        [0x80, 0x6d, 0, 0]
    );
}

#[test]
fn section_and_plt_fields_respect_byte_order_and_opcode_bits() {
    let src = "addi 3,4,x@sectoff
               addi 3,4,x@sectoff@l
               lis 3,x@sectoff@h
               lis 3,x@sectoff@ha
               addi 3,4,x@plt@l
               lis 3,x@plt@h
               lis 3,x@plt@ha\n";
    for (arch, delta) in [("powerpc", 2), ("powerpc64", 2), ("powerpc64le", 0)] {
        let kinds = [33, 34, 35, 36, 29, 30, 31];
        let expected = kinds
            .into_iter()
            .enumerate()
            .map(|(i, k)| (4 * i as u64 + delta, k, 0))
            .collect::<Vec<_>>();
        assert_eq!(relocations(arch, src), expected);
    }
    let ds = "ld 3,x@sectoff(4)\nld 3,x@sectoff@l(4)\nld 3,x@plt@l(4)\n";
    assert_eq!(
        relocations("powerpc64", ds),
        [(2, 61, 0), (6, 62, 0), (10, 60, 0)]
    );
    assert_eq!(
        relocations("powerpc64le", ds),
        [(0, 61, 0), (4, 62, 0), (8, 60, 0)]
    );
}

#[test]
fn power10_no_toc_calls_and_prefixed_tls_references() {
    let src = "bl __tls_get_addr@notoc(x@tlsgd)
               b target@notoc
               pld 3,x@got@dtprel@pcrel(0),1\n";
    for arch in ["powerpc64", "powerpc64le"] {
        assert_eq!(
            relocations(arch, src),
            [(0, 107, 0), (0, 116, 0), (4, 116, 0), (8, 151, 0)]
        );
    }
    // GNU as chooses REL24_P9NOTOC for targets without POWER10 instructions.
    assert_eq!(relocations("ppc620", "bl target@notoc\n"), [(0, 124, 0)]);
}

#[test]
fn invalid_abi_or_field_does_not_drop_the_modifier() {
    for (arch, src, needle) in [
        ("powerpc64", "lwz 3,x@sda21(0)", "32-bit PowerPC object"),
        ("powerpc64le", "addi 3,4,x@sdarel", "32-bit PowerPC object"),
        ("powerpc", "lwz 3,8@sda21(0)", "needs a symbol"),
        ("powerpc", "addi 3,4,9@sectoff", "needs a symbol"),
        ("powerpc64", "ld 3,x@sectoff@ha(4)", "DS-form"),
        ("powerpc64", "ld 3,x@plt@h(4)", "DS-form"),
        ("powerpc", "bl target@notoc", "64-bit object"),
        ("powerpc64", "ba target@notoc", "24-bit PC-relative"),
        ("powerpc64", "beq target@notoc", "24-bit PC-relative"),
    ] {
        let err = errors_for(arch, &format!("{src}\n"));
        assert!(err.contains(needle), "{arch} {src}: {err}");
    }
    for src in [
        "x: lwz 3,x@sda21(0)",
        "x: addi 3,4,x@sectoff",
        "x: lis 3,x@plt@ha",
    ] {
        let asm = assemble_flat_for("powerpc", &format!("{src}\n"), 0);
        assert!(asm.diags.has_errors(), "{src}");
    }
}

#[test]
fn elfv2_local_entry_points_preserve_visibility_aliases_and_branch_targets() {
    let src = r#"
        .abiversion 2
        .text
        .hidden fn
        .type fn,@function
    fn:
        addis 2,12,(.TOC.-fn)@ha
        addi 2,2,(.TOC.-fn)@l
        .localentry fn, body-fn
    body:
        blr
        .set alias,fn
        bl fn
        b alias
        .quad fn@localentry
    "#;
    for (arch, field) in [("powerpc64le", 0), ("powerpc64", 2)] {
        let asm = assemble_for(arch, src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            relocations(arch, src),
            [
                (field, 252, field as i64),
                (field + 4, 250, field as i64 + 4),
                (12, 10, 0),
                (16, 10, 0),
                (20, 117, 0)
            ]
        );
        let targets: Vec<_> = asm
            .relocs
            .iter()
            .map(|r| {
                let sym = asm.symbols.get(r.symbol.unwrap());
                (asm.interner.get(sym.name), sym.target_flags)
            })
            .collect();
        assert_eq!(
            targets,
            [
                (".TOC.", 0),
                (".TOC.", 0),
                ("fn", 0x60),
                ("alias", 0x60),
                ("fn", 0x60)
            ]
        );
        let bytes = rsasm::output::elf::build(&asm).unwrap();
        let le = field == 0;
        let word = |offset: usize| {
            let v = bytes[offset..offset + 4].try_into().unwrap();
            if le {
                u32::from_le_bytes(v)
            } else {
                u32::from_be_bytes(v)
            }
        };
        assert_eq!(word(48), 2); // EF_PPC64_ABI
        // Read st_other from the actual ELF64 symbol table.
        let low = if le { 0 } else { 4 };
        let shoff = word(40 + low) as usize;
        let symtab = (shoff..bytes.len())
            .step_by(64)
            .find(|i| word(i + 4) == 2)
            .unwrap();
        let start = word(symtab + 24 + low) as usize;
        let size = word(symtab + 32 + low) as usize;
        assert!(
            bytes[start..start + size]
                .as_chunks::<24>()
                .0
                .iter()
                .any(|s| s[5] == 0x62)
        );
    }
}

#[test]
fn powerpc_local_entry_offset_encoding_uses_the_elfv2_table() {
    for (n, code) in [(0, 0), (1, 1), (4, 2), (8, 3), (16, 4), (32, 5), (64, 6)] {
        let asm = assemble_for("powerpc64le", &format!("foo: blr\n.localentry foo,{n}\n"));
        let obj = rsasm::output::elf::build(&asm).unwrap();
        assert_eq!(&obj[48..52], &2u32.to_le_bytes());
        let (_, sym) = asm
            .symbols
            .iter()
            .find(|(_, s)| asm.interner.get(s.name) == "foo")
            .unwrap();
        assert_eq!(sym.target_flags, code << 5);
    }
    for src in [
        ".localentry foo,2",
        ".localentry foo,7",
        ".localentry foo,128",
        ".localentry foo,unresolved",
        ".abiversion 3",
        ".abiversion 1\n.localentry f,8",
        ".localentry f,8\n.abiversion 1",
    ] {
        assert!(!errors_for("powerpc64", src).is_empty());
    }
    assert!(!errors_for("powerpc", ".abiversion 2").is_empty());
}

#[test]
fn toc_entries_align_and_use_the_target_pointer_size() {
    for (arch, width, kind) in [
        ("powerpc", 4, 1),
        ("powerpc64", 8, 38),
        ("powerpc64le", 8, 38),
    ] {
        let src = ".section .toc,\"aw\",@progbits\n.byte 1\n.tc foo[TC],foo+3,42\n";
        let asm = assemble_for(arch, src);
        assert_eq!(relocations(arch, src), [(width, kind, 3)]);
        let bytes = section(&asm, ".toc");
        assert_eq!(bytes.len(), 3 * width as usize);
        assert_eq!(
            bytes[if arch == "powerpc64le" {
                16
            } else {
                bytes.len() - 1
            }],
            42
        );
    }
    for src in [".tc x[TC]", ".tc x[TC,foo", ".tc ,x", ".tc foo,"] {
        assert!(!errors_for("powerpc64le", src).is_empty());
    }
}

#[test]
fn elfv1_descriptors_relocate_the_toc_against_symbol_zero() {
    let src = ".abiversion 1\n.section .opd,\"aw\",@progbits\nf: .quad .Lentry, .TOC.@tocbase, 0\n.data\n.quad .TOC.@tocbase+8, .TOC.@tocbase-4\n.text\n.Lentry: blr\n";
    for arch in ["powerpc64", "powerpc64le"] {
        let asm = assemble_for(arch, src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let entries: Vec<_> = asm
            .relocs
            .iter()
            .filter(|r| r.kind == 51)
            .map(|r| (r.offset, r.symbol, r.addend))
            .collect();
        assert_eq!(entries, [(8, None, 0), (0, None, 8), (8, None, -4)]);
        assert!(asm.relocs.iter().any(|r| r.kind == 38 && r.offset == 0));
    }
    for src in [
        ".long .TOC.@tocbase\n",
        ".quad symbol@tocbase\n",
        ".quad .TOC.@tocbase + other\n",
    ] {
        assert!(errors_for("powerpc64", src).contains("tocbase"));
    }
    assert!(errors_for("powerpc", ".quad .TOC.@tocbase\n").contains("tocbase"));
    assert!(
        assemble_flat_for("powerpc64", ".quad .TOC.@tocbase\n", 0)
            .diags
            .has_errors()
    );
}

#[test]
fn power10_pcrel_opt_hints_follow_the_address_relocation_after_padding() {
    let src = ".space 60
        pld 9,r2@got@pcrel(0),1
        .Lafter:
        lwz 3,0(9)
        pld 10,arg@got@pcrel(0),1
        .Lsecond:
        nop
        .reloc .Lsecond-8,R_PPC64_PCREL_OPT,.-(.Lsecond-8)
        ld 4,0(10)
        .reloc .Lafter-8,R_PPC64_PCREL_OPT,8
        bl f0@notoc
        .data
        .quad 0
        r2: .quad 12\n";
    for arch in ["powerpc64", "powerpc64le"] {
        assert_eq!(
            relocations(arch, src),
            [
                (64, 133, 0),
                (64, 123, 8),
                (76, 133, 0),
                (76, 123, 12),
                (92, 116, 0)
            ]
        );
    }
    for addend in ["4", "10", "12", "missing"] {
        let invalid =
            format!("pld 9,a@got@pcrel(0),1\n.reloc 0,R_PPC64_PCREL_OPT,{addend}\nlwz 3,0(9)\n");
        assert!(errors_for("powerpc64", &invalid).contains("following instruction"));
    }
    let missing = ".space 12\n.reloc 0,R_PPC64_PCREL_OPT,8\n";
    assert!(errors_for("powerpc64le", missing).contains("same offset"));
    assert!(errors_for("powerpc", missing).contains("unknown relocation"));
}

#[test]
fn explicit_power_relocations_respect_field_width_and_object_class() {
    assert_eq!(
        relocations("powerpc", ".long 0\n.reloc 0,R_PPC_PLTREL24,f+4\n"),
        [(0, 18, 4)]
    );
    assert_eq!(
        relocations("powerpc64", ".quad 0\n.reloc 0,R_PPC64_TOC\n"),
        [(0, 51, 0)]
    );
    assert_eq!(
        relocations("powerpc64", ".short 0\n.reloc 0,R_PPC64_TOC16_LO_DS,item\n"),
        [(0, 64, 0)]
    );
    assert!(
        errors_for("powerpc64le", ".long 0\n.reloc 0,R_PPC64_GOT_PCREL34,x\n")
            .contains("outside section")
    );
    assert!(
        errors_for("powerpc64", ".long 0\n.reloc 0,R_PPC64_PLTREL24,x\n")
            .contains("unknown relocation")
    );
}

#[test]
fn plt_after_the_tls_argument_qualifies_the_call_target() {
    let vars = ".section .tbss,\"awT\",@nobits\nr2: .space 4\n.text\n";
    let source =
        format!("{vars}bl __tls_get_addr(r2@tlsgd)@plt+32768\nbl __tls_get_addr(r2@tlsld)@PLT\n");
    assert_eq!(
        relocations("powerpc", &source),
        [(0, 95, 0), (0, 18, 32768), (4, 96, 0), (4, 18, 0)]
    );
    assert_eq!(
        relocations(
            "powerpc64",
            &format!("{vars}bl __tls_get_addr(r2@tlsgd)@notoc\n")
        ),
        [(0, 107, 0), (0, 116, 0)]
    );
    assert!(errors_for("powerpc64", &source).contains("only in PowerPC32"));
    assert!(errors_for("powerpc", "lwz 3,4(5)@plt\n").contains("unexpected token"));
    assert!(errors_for("powerpc", "bl __tls_get_addr(x@got)@plt\n").contains("call's argument"));
}
