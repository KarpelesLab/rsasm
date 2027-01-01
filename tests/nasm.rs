//! NASM dialect regression tests. Check encodings against the architecture
//! manuals and exact label offsets. `tools/nasm-diff/run.sh` independently
//! checks compatibility with NASM.

mod common;

#[cfg(feature = "x86")]
mod nasm {
    use super::common::*;
    use rsasm::lexer::Dialect::Nasm;
    use rsasm::section::SectionId;

    /// The bytes of a NASM flat binary's first section.
    fn flat(src: &str) -> String {
        hex(&text_dialect("x86-64", Nasm, src))
    }

    /// The named section's bytes from a relocatable NASM object.
    fn sect(arch: &str, src: &str, name: &str) -> String {
        let asm = assemble_dialect(arch, Nasm, src);
        assert!(
            !asm.diags.has_errors(),
            "assembly failed:\n{}\nsource:\n{src}",
            asm.diags.render(&asm.sm, false)
        );
        hex(&section(&asm, name))
    }

    /// NASM turns an index with nothing else into a base, which is four
    /// bytes shorter: an index on its own needs a displacement. GNU as does
    /// not, so this only holds in the NASM dialect. Every value here came
    /// from NASM 2.16.03.
    #[test]
    fn an_index_with_no_base_becomes_one() {
        assert_eq!(flat("bits 32\ncmp bl,[esi*1]"), "3a 1e");
        assert_eq!(flat("bits 32\ncmp bl,[esi*2]"), "3a 1c 36");
        assert_eq!(flat("bits 32\ncmp bl,[esi*4]"), "3a 1c b5 00 00 00 00");
        assert_eq!(flat("bits 32\ncmp bl,[esi*1+4]"), "3a 5e 04");
        assert_eq!(flat("bits 32\ncmp bl,[esi*2+4]"), "3a 5c 36 04");
        // The stack pointer can be a base but never an index, so `*1` is
        // the only scale it has at all.
        assert_eq!(flat("bits 32\ncmp bl,[esp*1]"), "3a 1c 24");
        assert_eq!(flat("lea rax,[rsp*1+8]"), "48 8d 44 24 08");
        // A base written after the index keeps the scale it was given.
        assert_eq!(flat("bits 32\ncmp bl,[esi*2+eax]"), "3a 1c 70");
        assert_eq!(flat("bits 32\ncmp bl,[esi*1+eax]"), "3a 1c 30");
        assert_eq!(flat("lea rax,[rax*2+8]"), "48 8d 44 00 08");
        assert_eq!(flat("lea rax,[r13*1]"), "49 8d 45 00");
    }

    #[test]
    fn floating_point_data_preserves_target_significands() {
        assert_eq!(flat("db 1.0,-0.0\ndw 1.0"), "38 80 00 3c");
        assert_eq!(flat("dd 1.000000059604644775390626"), "01 00 80 3f");
        assert_eq!(
            flat("dt 1.0000000000000000001"),
            "01 00 00 00 00 00 00 80 ff 3f"
        );
        assert_eq!(
            flat("do 1.0000000000000000000000000000000002"),
            "01 00 00 00 00 00 00 00 00 00 00 00 00 00 ff 3f"
        );
    }

    #[test]
    fn data_directives_and_numbers() {
        assert_eq!(flat("db 1,2,0xff,-1"), "01 02 ff ff");
        assert_eq!(
            flat("dw 0x1234\ndd 0x11223344\ndq 1"),
            "34 12 44 33 22 11 01 00 00 00 00 00 00 00"
        );
        // The three kinds of string, and a byte-packed number.
        assert_eq!(flat("db 'AB', \"cd\", `e\\n`"), "41 42 63 64 65 0a");
        assert_eq!(flat("dw 'ab'"), "61 62");
        // NASM number spellings.
        assert_eq!(
            flat("db 0ffh, $0f, 0h1f, 17q, 0b1010, 0y11"),
            "ff 0f 1f 0f 0a 03"
        );
    }

    #[test]
    fn equ_and_local_labels() {
        // A `.local` label belongs to the last non-local one.
        assert_eq!(
            flat("base:\n.x: db 1\nn equ 3\n.y: db 2\ndw base.x, base.y, n"),
            "01 02 00 00 01 00 03 00"
        );
    }

    #[test]
    fn single_line_macros_and_assign() {
        assert_eq!(
            flat(
                "%define twice(x) ((x)*2)\n%assign i 0\n%rep 3\ndb twice(i)\n%assign i i+1\n%endrep"
            ),
            "00 02 04"
        );
        // `%xdefine` expands its body once, at definition.
        assert_eq!(
            flat("%define a 1\n%xdefine b a\n%define a 2\ndb b, a"),
            "01 02"
        );
    }

    #[test]
    fn multi_line_macros() {
        // Parameter count with a default, `%0`, and a greedy tail.
        assert_eq!(
            flat("%macro m 1-2 9\ndb %0, %1, %2\n%endmacro\nm 1\nm 1,2"),
            "02 01 09 02 01 02"
        );
        assert_eq!(
            flat("%macro all 1+\ndb %1\n%endmacro\nall 1,2,3"),
            "01 02 03"
        );
        // `%rotate` walks the arguments.
        assert_eq!(
            flat("%macro rev 1-*\n%rep %0\n%rotate -1\ndb %1\n%endrep\n%endmacro\nrev 1,2,3"),
            "03 02 01"
        );
        // `%%` gives each expansion its own label.
        assert_eq!(
            flat("%macro two 0\n%%a: db 1\ndb %%a - $$\n%endmacro\ntwo\ntwo"),
            "01 00 01 02"
        );
    }

    #[test]
    fn conditionals() {
        assert_eq!(
            flat(
                "%define X 1\n%ifdef X\ndb 1\n%endif\n%ifnum 5\ndb 2\n%endif\n\
                 %ifidn a, a\ndb 3\n%endif\n%if X == 1\ndb 4\n%else\ndb 5\n%endif"
            ),
            "01 02 03 04"
        );
    }

    #[test]
    fn forward_immediate_sizes_preserve_register_values_and_relocations() {
        // In long mode a 32-bit GPR write zero-extends, REX.W C7 /0
        // sign-extends and REX.W B8+rd has an eight-byte immediate.
        for (source, expected) in [
            ("mov r9,len\nlen equ $-$$", "41 b9 06 00 00 00"),
            ("mov r8,len\nlen equ $$-$", "49 c7 c0 f9 ff ff ff"),
            ("mov rax,n\nn equ 0xffffffff", "b8 ff ff ff ff"),
            ("mov rax,n\nn equ -0x80000000", "48 c7 c0 00 00 00 80"),
            (
                "mov rax,n\nn equ 0x100000000",
                "48 b8 00 00 00 00 01 00 00 00",
            ),
            (
                "mov rax,n\nn equ -0x80000001",
                "48 b8 ff ff ff 7f ff ff ff ff",
            ),
            (
                "push n\nadd eax,n\nimul rax,n\nn equ $-$$",
                "6a 09 83 c0 09 48 6b c0 09",
            ),
            ("sub eax,n\nn equ -128", "83 e8 80"),
            ("add ax,n\nn equ 127", "66 83 c0 7f"),
            ("add rax,n\nn equ 128", "48 05 80 00 00 00"),
            ("add ecx,n\nn equ -129", "81 c1 7f ff ff ff"),
        ] {
            let src = format!("bits 64\n{source}");
            assert_eq!(flat(&src), expected, "{source}");
            assert_eq!(sect("x86-64", &src, ".text"), expected, "{source}");
        }
        // An address still needs the full relocation even at a low origin.
        assert_eq!(
            flat("bits 64\nmov rax,target\ntarget: nop"),
            "48 b8 0a 00 00 00 00 00 00 00 90"
        );
        assert_eq!(
            flat("bits 64\njmp end1\ntimes 3-($-$$) mov rax,end1\nend1: ret"),
            "eb 0a 48 b8 0c 00 00 00 00 00 00 00 c3"
        );
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern dest\nmov rax,dest\nmov rbx,dword dest\nadd ecx,dest\npush dest",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.kind))
                .collect::<Vec<_>>(),
            [(2, 1), (13, 11), (19, 10), (24, 11)]
        );
    }

    #[test]
    fn nasm_strict_pins_immediate_widths() {
        assert_eq!(
            flat("bits 64\nmov rax,strict qword 1\nmov rax,dword strict 1\nmov rax,dword 1"),
            "48 b8 01 00 00 00 00 00 00 00 48 c7 c0 01 00 00 00 48 c7 c0 01 00 00 00"
        );
        assert_eq!(
            flat("bits 64\nadd eax,strict byte 255\nadd eax,strict 1\nshl eax,strict byte 1"),
            "83 c0 ff 05 01 00 00 00 c1 e0 01"
        );
        assert_eq!(
            flat("bits 64\npush strict 1\npush byte 255\nimul eax,strict 1"),
            "68 01 00 00 00 6a ff 69 c0 01 00 00 00"
        );
        for bad in [
            "sub eax,strict word 1",
            "push strict byte 256",
            "mov rax,byte 1",
            "mov eax,strict ebx",
        ] {
            assert!(!errors_dialect("x86-64", Nasm, bad).is_empty(), "{bad}");
        }
    }

    #[test]
    fn gotpc_uses_the_section_base_except_for_rip_relative_operands() {
        // i386 psABI R_386_GOTPC and AMD64 psABI R_X86_64_GOTPC32
        // both write GOT + A - P. A includes the distance from $$ to P.
        let asm = assemble_dialect(
            "i386",
            Nasm,
            "extern _GLOBAL_OFFSET_TABLE_\nnop\ndd _GLOBAL_OFFSET_TABLE_ wrt ..gotpc\n\
             fun: call .here\n.here: pop ebx\nadd ebx,_GLOBAL_OFFSET_TABLE_+$$-.here wrt ..gotpc",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.kind))
                .collect::<Vec<_>>(),
            [(1, 10), (13, 10)]
        );
        let text = section(&asm, ".text");
        assert_eq!(&text[1..5], &1i32.to_le_bytes());
        assert_eq!(&text[13..17], &3i32.to_le_bytes());

        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern _GLOBAL_OFFSET_TABLE_\nnop\ndd _GLOBAL_OFFSET_TABLE_+8 wrt ..gotpc\n\
             lea rdi,[rel _GLOBAL_OFFSET_TABLE_ wrt ..gotpc]\ndq item wrt ..gotoff\n\
             section .data\ndd 3\nitem: dd 4",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.kind, r.addend))
                .collect::<Vec<_>>(),
            [(1, 26, 9), (8, 26, -4), (12, 25, 4)]
        );
    }

    #[test]
    fn initial_exec_wrt_relocations_require_tls_symbols() {
        for (arch, src, kind) in [
            ("i386", "mov eax,[tid wrt ..tlsie]", 15),
            ("x86-64", "mov rax,[rel tid wrt ..gottpoff]", 22),
        ] {
            let asm = assemble_dialect(arch, Nasm, &format!("extern tid\n{src}"));
            assert!(
                !asm.diags.has_errors(),
                "{}",
                asm.diags.render(&asm.sm, false)
            );
            assert_eq!(asm.relocs.len(), 1);
            assert_eq!(asm.relocs[0].kind, kind);
            let sym = asm.symbols.get(asm.relocs[0].symbol.unwrap());
            assert_eq!(sym.ty, rsasm::symbol::SymType::Tls);
            let err = errors_dialect(arch, Nasm, &format!("{src}\nsection .data\ntid: dd 0"));
            assert!(err.contains("outside a thread-local section"), "{err}");
        }
        assert!(!errors_dialect("x86-64", Nasm, "extern tid\ndd tid wrt ..tlsie").is_empty());
    }

    #[test]
    fn near_and_far_control_transfers() {
        // Intel SDM Vol. 2, CALL/JMP. EA and 9A store the offset first
        // and always end in a 16-bit selector. The 66 prefix changes
        // only the offset width.
        assert_eq!(
            flat("bits 16\njmp 0x1234:0x5678\ncall dword 0x1234:0x56789abc"),
            "ea 78 56 34 12 66 9a bc 9a 78 56 34 12"
        );
        assert_eq!(
            flat("bits 32\njmp word 1:2\ncall 1:word 2"),
            "66 ea 02 00 01 00 66 9a 02 00 01 00"
        );
        // FF /2 and /4 are near, /3 and /5 are far. A NASM size
        // qualifier alone never changes the operation.
        assert_eq!(
            flat("bits 16\njmp dword [bx]\njmp far [bx]\ncall far dword [bx]"),
            "66 ff 27 ff 2f 66 ff 1f"
        );
        assert_eq!(
            flat("bits 32\ncall word far [eax]\njmp far [eax]\ncall near [eax]"),
            "66 ff 18 ff 28 ff 10"
        );
        assert_eq!(
            flat("bits 64\ncall far [rax]\njmp far dword [rax]\njmp near [rax]"),
            "48 ff 18 ff 28 ff 20"
        );
        for bad in [
            "bits 64\njmp 1:2",
            "bits 64\ncall dword [rax]",
            "bits 32\njmp far eax",
            "jmp near 1:2",
            "jmp 0x10000:0",
            "jmp word 0:0x10000",
            "call word 0:dword 1",
            "call byte 0:1",
            "call far zword [bx]",
        ] {
            assert!(!errors_dialect("x86-64", Nasm, bad).is_empty(), "{bad}");
        }
        let asm = assemble_dialect(
            "i386",
            Nasm,
            "bits 32\nextern seg1, dest\njmp seg1:dest+7\ncall word seg1:dest-4",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.kind))
                .collect::<Vec<_>>(),
            [(1, 1), (5, 20), (9, 20), (11, 20)]
        );
    }

    #[test]
    fn x87_stack_operands_and_popping_shorthands() {
        // Intel SDM Vol. 2, FSUB/FSUBR and FDIV/FDIVR. D8 writes ST0
        // and DC writes ST(i). The two encodings reverse /4 and /5
        // (likewise /6 and /7). DE pops after writing ST(i).
        for bits in [16, 32, 64] {
            for i in 0..8 {
                let bytes = text_dialect(
                    "x86-64",
                    Nasm,
                    &format!(
                        "bits {bits}\nfld ST{i}\nfsub st{i}\nfsub st{i},st0\nfsubr st{i},st0\n\
                     fdiv st{i},st0\nfdivr st{i},st0\nfdivp st{i},st0\nfstp st{i}"
                    ),
                );
                assert_eq!(
                    bytes,
                    [
                        0xd9,
                        0xc0 + i,
                        0xd8,
                        0xe0 + i,
                        0xdc,
                        0xe8 + i,
                        0xdc,
                        0xe0 + i,
                        0xdc,
                        0xf8 + i,
                        0xdc,
                        0xf0 + i,
                        0xde,
                        0xf8 + i,
                        0xdd,
                        0xd8 + i,
                    ]
                );
            }
        }
        assert_eq!(
            flat("fadd\nfsub\nfsubr\nfdiv\nfdivr\nfmul"),
            "de c1 de e9 de e1 de f9 de f1 de c9"
        );
        assert_eq!(
            flat("fxch st0,st3\nfxch st4,st0\nfcom st0,st5\nfucomp st0,st6\nfcmovne st7\nfsetpm"),
            "d9 cb d9 cc d8 d5 dd ee db cf db e4"
        );
        for bad in ["fld st8", "fxch st1,st2", "fsubp st0,st1", "fcom st1,st0"] {
            assert!(!errors_dialect("x86-64", Nasm, bad).is_empty(), "{bad}");
        }
    }

    #[test]
    fn earlier_branch_growth_can_be_absorbed_by_padding() {
        // Intel SDM, Jcc rel8: signed byte measured from the end of Jcc.
        // The first Jcc grows by four bytes. The target remains at 272.
        for pad in ["align 16", "alignb 16", "times 272-($-$$) db 0"] {
            for (prefix, distance) in [(11, 126), (10, 127), (9, 128)] {
                let src = format!(
                    "bits 64\ntimes {prefix} db 0x90\njno dest\ntimes 127 db 0x90\n\
                     jne dest\ntimes 121 db 0x90\n{pad}\ndest: ret"
                );
                let raw = text_dialect("x86-64", Nasm, &src);
                assert_eq!(sect("x86-64", &src, ".text"), hex(&raw));
                assert_eq!(raw.len(), 273, "{src}");
                assert_eq!(&raw[prefix..prefix + 2], &[0x0f, 0x81]);
                let j = prefix + 6 + 127;
                if distance < 128 {
                    assert_eq!(&raw[j..j + 2], &[0x75, distance], "{src}");
                } else {
                    assert_eq!(&raw[j..j + 6], &[0x0f, 0x85, 124, 0, 0, 0], "{src}");
                }
                assert_eq!(raw[272], 0xc3);
            }
        }
        // With fixed padding growth moves the target too. A backward
        // branch past that target still has the full -128 reach.
        let raw = text_dialect(
            "x86-64",
            Nasm,
            "bits 64\njno dest\njne dest\ntimes 128 db 0\ndest: times 126 db 0\njne dest\nalign 16",
        );
        assert_eq!(&raw[6..12], &[0x0f, 0x85, 128, 0, 0, 0]);
        assert_eq!(&raw[266..268], &[0x75, 0x80]);
    }

    #[test]
    fn times_and_boot_sector_tail() {
        assert_eq!(flat("times 3 db 0x90"), "90 90 90");
        // The classic `times 510-($-$$) db 0` padding to a 512-byte sector.
        let boot = flat("bits 16\ntimes 510-($-$$) db 0\ndw 0xaa55");
        assert_eq!(boot.len(), 512 * 3 - 1); // 512 bytes as "xx " groups
        assert!(boot.ends_with("55 aa"));
    }

    #[test]
    fn fixed_and_deferred_times_preserve_the_whole_pattern() {
        let fixed = text_dialect(
            "x86-64",
            Nasm,
            "db 0xaa\nstart: times 137 db 1,2,3\ntimes 414-($-start) db 7\ndw $-start",
        );
        let mut want = vec![0xaa];
        want.extend([1, 2, 3].repeat(137));
        want.extend([7, 7, 7, 0x9e, 1]);
        assert_eq!(fixed, want);

        // The jump grows to five bytes, so the original repeat count
        // computed with a short jump must be recomputed before writing.
        let deferred = text_dialect(
            "x86-64",
            Nasm,
            "jmp done\ntimes 142-($-$$) db 1,2,3\ndone: ret",
        );
        let mut want = vec![0xe9, 0x9b, 1, 0, 0];
        want.extend([1, 2, 3].repeat(137));
        want.push(0xc3);
        assert_eq!(deferred, want);
    }

    #[test]
    fn times_repeats_whole_patterns_after_layout() {
        assert_eq!(
            flat("times 8-($-$$) db 1,2"),
            "01 02 01 02 01 02 01 02 01 02 01 02 01 02 01 02"
        );
        assert_eq!(
            flat("jmp done\ntimes 8-($-$$) db 1,2\ndone: ret"),
            "eb 0c 01 02 01 02 01 02 01 02 01 02 01 02 c3"
        );
        assert_eq!(
            flat("jmp done\ntimes 4-($-$$) mov eax, 5\ndone: ret"),
            "eb 0a b8 05 00 00 00 b8 05 00 00 00 c3"
        );
        assert_eq!(
            flat("jmp done\ntimes 2-($-$$) dw 0x1234\ndone: ret"),
            "eb 00 c3"
        );
        let error = errors_dialect("x86-64", Nasm, "jmp done\ntimes 1-($-$$) db 1,2\ndone: ret");
        assert_eq!(error.matches("negative").count(), 1, "{error}");

        // The count is -3 with a short jump, then zero once it widens.
        let wide = text_dialect(
            "x86-64",
            Nasm,
            "jmp done\ntimes ($-$$)-5 db 1,2\ntimes 200 db 0\ndone: ret",
        );
        assert_eq!(wide.len(), 206);
        assert_eq!(&wide[..5], &[0xe9, 200, 0, 0, 0]);

        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern target\njmp done\ntimes 4-($-$$) dd target+1, target-2\ndone: ret",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let fields: Vec<_> = asm
            .relocs
            .iter()
            .map(|r| (r.offset, r.kind, r.addend))
            .collect();
        assert_eq!(fields, [(2, 10, 1), (6, 10, -2), (10, 10, 1), (14, 10, -2)]);
    }

    #[test]
    fn times_relaxes_each_branch_at_its_own_address() {
        // $ stays at the start of TIMES. The 64th short backward jump
        // reaches exactly -128. The next needs a 32-bit displacement.
        let back = text_dialect("x86-64", Nasm, "times 66 jmp $");
        assert_eq!(back.len(), 138);
        assert_eq!(
            &back[126..],
            &[
                0xeb, 0x80, 0xe9, 0x7b, 0xff, 0xff, 0xff, 0xe9, 0x76, 0xff, 0xff, 0xff
            ]
        );
        // The initial jump grows from 2 to 3 bytes. This leaves 70 copies,
        // of which the final 64 have a short form.
        let fwd = text_dialect(
            "x86-64",
            Nasm,
            "bits 16\njmp done\ntimes 73-($-$$) jmp done\ndone: ret",
        );
        assert_eq!(fwd.len(), 150);
        assert_eq!(&fwd[..6], &[0xe9, 146, 0, 0xe9, 143, 0]);
        assert_eq!(&fwd[18..23], &[0xe9, 128, 0, 0xeb, 126]);
        assert_eq!(&fwd[147..], &[0xeb, 0, 0xc3]);
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern dest\njmp done\ntimes 5-($-$$) jmp dest\ndone: ret",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            asm.relocs
                .iter()
                .map(|r| (r.offset, r.addend))
                .collect::<Vec<_>>(),
            [(3, -4), (8, -4), (13, -4)]
        );
    }

    #[test]
    fn reservations_check_each_count_after_layout() {
        for (src, reason) in [
            ("times n resw 0\nn equ -5", "`times` count -5 is negative"),
            ("times n resw -1\nn equ -5", "`times` count -5 is negative"),
            ("times n resb 0\nn equ 268435457", "too large"),
            ("times n resq -1\nn equ 0", "`res` count -1 is negative"),
            ("times n resb 0\nextern n", "must be an absolute value"),
            ("absolute 4\nresw -1", "negative"),
            ("resw 1<<63", "negative"),
            ("resd 1<<62", "exceeds the address range"),
            ("times n resw 1<<61\nn equ 4", "exceeds the address range"),
            ("section .bss\ntimes n dw ?\nn equ -1", "negative"),
        ] {
            let err = errors_dialect("x86-64", Nasm, src);
            assert_eq!(err.matches(reason).count(), 1, "{src}: {err}");
        }
        // A short jump would make the count negative. It settles at one
        // when the branch grows to five bytes.
        for reserve in ["times ($-$$)-4 resw 1", "resw ($-$$)-4"] {
            let bytes = text_dialect(
                "x86-64",
                Nasm,
                &format!("jmp done\n{reserve}\ntimes 200 db 0\ndone: ret"),
            );
            assert_eq!(bytes.len(), 208);
            assert_eq!(&bytes[..7], &[0xe9, 202, 0, 0, 0, 0, 0]);
        }
        assert_eq!(
            flat("start: resw 2\ntimes $-start db 1"),
            "00 00 00 00 01 01 01 01"
        );
        assert_eq!(flat("resb (1<<62)*4\nret"), "c3");
    }

    #[test]
    fn times_can_defer_immediate_widths_and_reservations() {
        assert_eq!(
            flat("jmp done\ntimes 4-($-$$) add eax,n\ndone: ret\nn equ 127"),
            "eb 06 83 c0 7f 83 c0 7f c3"
        );
        assert_eq!(
            flat("jmp done\ntimes 4-($-$$) mov rax,n\ndone: ret\nn equ 42"),
            "eb 0a b8 2a 00 00 00 b8 2a 00 00 00 c3"
        );
        assert_eq!(
            flat("jmp done\ntimes 4-($-$$) resw 2\ndone: ret"),
            "eb 08 00 00 00 00 00 00 00 00 c3"
        );
        assert_eq!(
            flat("absolute 4\ntimes 3 resw 2\nend1: resb 1\nsection .text\ndb end1"),
            "10"
        );
    }

    /// NASM manual §3.2.1 allows a type and another list inside DUP.
    #[test]
    fn dup_repeats_nested_data_and_typed_elements() {
        assert_eq!(flat("db 3 dup(0)"), "00 00 00");
        assert_eq!(flat("db 0 dup (1), 2"), "02");
        assert_eq!(flat("db (1+2) DUP (33, 34), 35"), "21 22 21 22 21 22 23");
        assert_eq!(
            flat("db 2 dup ('xy', 2 dup word (0x1234), 7), 8"),
            "78 79 34 12 34 12 07 78 79 34 12 34 12 07 08"
        );
        assert_eq!(flat("db %(44,55)\ndw byte (?,44)"), "2c 37 00 2c");
        assert_eq!(flat("dw 2 dup ('A', 0x1234)"), "41 00 34 12 41 00 34 12");
        assert_eq!(flat("times 2 db 2 dup (1,2)"), "01 02 01 02 01 02 01 02");
        assert_eq!(
            flat("jmp done\ntimes 4-($-$$) db 2 dup (1,2)\ndone: ret"),
            "eb 08 01 02 01 02 01 02 01 02 c3"
        );
    }

    #[test]
    fn dup_copies_fixups_and_reserves_uninitialized_storage() {
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern target\nsection .data\ndd 0,2 dup (target+1, target-2)\nsection .bss\nbuf: db 2 dup dword (?, word ?, ?)",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let fields: Vec<_> = asm
            .relocs
            .iter()
            .map(|r| (r.offset, r.kind, r.addend))
            .collect();
        assert_eq!(fields, [(4, 10, 1), (8, 10, -2), (12, 10, 1), (16, 10, -2)]);
        let bss = asm
            .sections
            .iter()
            .find(|s| asm.interner.get(s.name) == ".bss")
            .unwrap();
        assert_eq!(bss.size, 20);
        assert!(asm.section_bytes(bss.id).is_empty());
    }

    #[test]
    fn dup_requires_a_valid_count_and_list() {
        for (src, msg) in [
            ("db -1 dup(0)", "out of range"),
            ("db n dup(0)", "constant"),
            ("db 3 dup(0", "parenthesized"),
            ("db 2 dup (1,)", "expected a value"),
            ("db 0x10000000 dup('0123456789abcdef')", "too large"),
        ] {
            let error = errors_dialect("x86-64", Nasm, src);
            assert!(error.contains(msg), "{src}: {error}");
        }
    }

    #[test]
    fn struc_lays_out_offsets() {
        // `struc`/`endstruc` define field offsets; `istruc`/`at` fill them.
        assert_eq!(
            flat(
                "struc point\n.x: resd 1\n.y: resw 1\nendstruc\n\
                 dd point.x, point.y, point_size\n\
                 istruc point\nat point.x, dd 1\nat point.y, dw 2\niend"
            ),
            "00 00 00 00 04 00 00 00 06 00 00 00 01 00 00 00 02 00"
        );
    }

    #[test]
    fn sixteen_bit_addressing() {
        // The 8086 addressing modes, which have their own ModRM layout.
        assert_eq!(
            flat("bits 16\nmov ax,[bx+si]\nmov ax,[bp+2]\nlodsw\npush es"),
            "8b 00 8b 46 02 ad 06"
        );
    }

    #[test]
    fn thirty_two_bit_forms() {
        // The accumulator moffs, the one-byte inc, and the segment/flag pushes.
        assert_eq!(
            flat("bits 32\nmov eax,[0x1000]\ninc eax\npush es\npusha"),
            "a1 00 10 00 00 40 06 60"
        );
    }

    #[test]
    fn sixty_four_bit_forms() {
        // `mov r64, imm` is a 32-bit load when the value fits, movabs for a
        // symbol; `[rel]` is RIP-relative.
        assert_eq!(
            flat("mov rax, 1\nmov rax, foo\nlea rax, [rel foo]\nfoo: ret"),
            "b8 01 00 00 00 48 b8 16 00 00 00 00 00 00 00 48 8d 05 00 00 00 00 c3"
        );
    }

    #[test]
    fn reserved_space_and_sections() {
        // `resb` in `.bss` reserves without emitting; the section carries the
        // size but no bytes.
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "section .bss\nbuf: resb 16\nsection .text\nret",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let bss = asm
            .sections
            .iter()
            .find(|s| asm.interner.get(s.name) == ".bss")
            .expect("a .bss section");
        assert_eq!(bss.size, 16);
        assert_eq!(hex(&asm.section_bytes(SectionId(0))), "c3");
    }

    #[test]
    fn qword_addresses_use_the_accumulator_moffs_forms() {
        assert_eq!(
            flat("mov rax,[qword 0x100000000]"),
            "48 a1 00 00 00 00 01 00 00 00"
        );
        assert_eq!(
            flat("mov [qword 0x123456789],rax"),
            "48 a3 89 67 45 23 01 00 00 00"
        );
        assert_eq!(flat("mov [qword 16],al"), "a2 10 00 00 00 00 00 00 00");
        // NASM warns and truncates a large unqualified address. Preserve it.
        assert_eq!(
            flat("mov rax,[0x100000000]"),
            "48 a1 00 00 00 00 01 00 00 00"
        );
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "extern target\nmov ax,[qword fs:target]\nmov [gs:qword target],eax\nmov [qword target wrt ..got],rax",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let relocs: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
        assert_eq!(relocs, [(3, 1), (13, 1), (23, 27)]);
        assert!(errors_dialect("x86-64", Nasm, "mov rax,[qword rbx+4]").contains("bare address"));
    }

    #[test]
    fn default_rel_makes_symbols_rip_relative() {
        // With `default rel`, a bare `[sym]` is RIP-relative; `[abs sym]`
        // overrides it back to absolute.
        assert_eq!(
            sect(
                "x86-64",
                "default rel\nextern g\nmov eax, [g]\nlea rsi, [g]\nmov rax, [abs g]\nret",
                ".text"
            ),
            "8b 05 00 00 00 00 48 8d 35 00 00 00 00 48 8b 04 25 00 00 00 00 c3"
        );
    }

    #[test]
    fn default_rel_exempts_fs_and_gs_unless_explicit() {
        let asm = assemble_dialect(
            "x86-64",
            Nasm,
            "default rel\nextern g\n\
             mov rax,[fs:g]\nmov rax,[gs:g]\nmov rax,[g]\n\
             mov rax,[fs:rel g]\nmov rax,[rel gs:g]\nmov rax,[abs gs:g]\n\
             mov rax,fs:[g]\nmov rax,gs:[rel g]",
        );
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let relocs: Vec<_> = asm.relocs.iter().map(|r| (r.kind, r.addend)).collect();
        let abs = (11, 0); // R_X86_64_32S
        let rel = (2, -4); // R_X86_64_PC32
        assert_eq!(relocs, [abs, abs, rel, rel, rel, abs, abs, rel]);
    }

    #[test]
    fn a_symbol_defined_here_relocates_against_its_section() {
        // Like NASM, a reference to a defined symbol names its section, so a
        // linker sees `.data + offset` rather than the label.
        let asm = assemble_dialect("x86-64", Nasm, "section .data\ndd val\nval: dd 0");
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(asm.relocs.len(), 1);
        let sym = asm.relocs[0].symbol.expect("a relocation symbol");
        assert_eq!(rsasm::symbol::SymType::Section, asm.symbols.get(sym).ty);
    }

    #[test]
    fn a_label_needs_no_colon_but_an_instruction_is_not_one() {
        // A word that is not an instruction is a label; one that is stays an
        // instruction.
        assert_eq!(flat("start db 1\ndb start"), "01 00");
        assert_eq!(flat("nop\nret"), "90 c3");
    }

    #[test]
    fn undefined_symbols_are_refused() {
        // NASM insists a symbol be defined or `extern`, rather than leaving it
        // to the linker.
        assert!(errors_dialect("x86-64", Nasm, "dd nowhere").contains("not defined"));
        // An `extern` one is fine.
        let asm = assemble_dialect("x86-64", Nasm, "extern ok\ndd ok");
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
    }
}
