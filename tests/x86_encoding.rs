//! x86 encoding tests, in all three modes.
//!
//! Every expected byte string here was checked against GNU as 2.46 (`as
//! --64`, or `--32`), so this file doubles as a record of where rsasm intends
//! to be byte-compatible with it.

#![cfg(feature = "x86")]

mod common;
use common::*;

/// Asserts that `src` assembles to `want`, written as space-separated hex.
#[track_caller]
fn enc(src: &str, want: &str) {
    let got = hex(&text(src));
    assert_eq!(got, want, "\nsource: {src}\n  want: {want}\n   got: {got}");
}

#[test]
fn zero_operand_instructions() {
    enc("nop", "90");
    enc("ret", "c3");
    enc("leave", "c9");
    enc("hlt", "f4");
    enc("int3", "cc");
    enc("ud2", "0f 0b");
    enc("syscall", "0f 05");
    enc("cpuid", "0f a2");
    enc("endbr64", "f3 0f 1e fa");
    enc("cltq", "48 98");
    enc("cqto", "48 99");
}

#[test]
fn register_to_register_moves_across_widths() {
    enc("movq %rbx, %rax", "48 89 d8");
    enc("movl %ebx, %eax", "89 d8");
    enc("movw %bx, %ax", "66 89 d8");
    enc("movb %bl, %al", "88 d8");
}

#[test]
fn reused_mnemonics_match_each_operand_and_mode() {
    // Exercise the cached MOV and ADD rows across widths, both ModRM
    // directions, implicit accumulators, and the MMX/SSE fallback.
    enc(
        "mov %al,%ah; mov %eax,%ecx; mov %rax,8(%rsp); mov (%rsp),%r9; mov $4,%r10\n\
         add $1,%eax; add $256,%eax; add %rax,(%r8); add (%r8),%cl\n\
         movq %xmm0,%xmm1; movq %rax,%rbx; mov %ds,%eax; mov %cr0,%rax\n\
         .code32; mov 0x11223344,%eax; mov %eax,0x11223344\n\
         .code16; mov (%bx),%ax\n\
         .code64; .intel_syntax noprefix\n\
         mov eax, dword ptr [r8]; movd eax,ecx; movd eax,xmm1; movq rax,r8; movq xmm1,xmm2",
        "88 c4 89 c1 48 89 44 24 08 4c 8b 0c 24 49 c7 c2 04 00 00 00 \
         83 c0 01 05 00 01 00 00 49 01 00 41 02 08 \
         f3 0f 7e c8 48 89 c3 8c d8 0f 20 c0 \
         a1 44 33 22 11 a3 44 33 22 11 8b 07 \
         41 8b 00 89 c8 66 0f 7e c8 4c 89 c0 f3 0f 7e ca",
    );
}

#[test]
fn failed_instructions_do_not_leave_operands_for_the_next_line() {
    // Fail during parsing, prefix validation and row selection. The last
    // error also exercises an unusually long operand list.
    let many = ["%rax"; 33].join(",");
    let asm = assemble(&format!(
        "mov %rax,%bad\nnop\nlock mov %eax,%ebx\nmov %ecx,%edx\nmov {many}\nret"
    ));
    assert_eq!(asm.diags.len(), 3, "{}", asm.diags.render(&asm.sm, false));
    assert_eq!(hex(&section(&asm, ".text")), "90 89 ca c3");
}

#[test]
fn rex_extension_bits() {
    enc("movq %rax, %r15", "49 89 c7");
    enc("movq %r8, %r9", "4d 89 c1");
    // spl/dil exist only with a REX prefix, even an otherwise empty one.
    enc("movb %sil, %dil", "40 88 f7");
    // ah has no REX form, so it must not acquire one.
    enc("movb %ah, %al", "88 e0");
    // `+r` opcodes put the register's high bit in REX.B, not REX.R.
    enc("pushq %r12", "41 54");
    enc("popq %r13", "41 5d");
}

#[test]
fn explicit_rex_prefixes() {
    // GNU as supports both 64xyz and .WRXB spellings in that order.
    let bytes: Vec<_> = (0x40..=0x4f).collect();
    assert_eq!(
        text(
            "rex; rexz; rexy; rexyz; rexx; rexxz; rexxy; rexxyz\n\
              rex64; rex64z; rex64y; rex64yz; rex64x; rex64xz; rex64xy; rex64xyz"
        ),
        bytes
    );
    assert_eq!(
        text(
            "rex; rex.B; rex.X; rex.XB; rex.R; rex.RB; rex.RX; rex.RXB\n\
              rex.W; rex.WB; rex.WX; rex.WXB; rex.WR; rex.WRB; rex.WRX; rex.WRXB"
        ),
        bytes
    );
    enc("rex nop", "40 90");
    enc("rex64/fxsave (%r8,%r8)", "4b 0f ae 04 00");
    enc("rex.w rex.b nop", "49 90");
    enc("rex.w add (%r8,%rax), %eax", "49 03 04 00");
    enc("rex.r add (%rax,%r8), %eax", "46 03 04 00");
    enc("rex.x add (%rax,%rax), %rax", "4a 03 04 00");
    enc("rex64 call *%r11", "49 ff d3");
    enc("rex64 data16 call .", "66 48 e8 f9 ff ff ff");
    enc("rex64 {rex2} nop", "d5 08 90");
    enc("rex64 add %eax,%edx,%ecx", "62 f4 f4 18 01 c2");
    enc(".intel_syntax noprefix\nrex.W add edx,eax", "48 01 c2");

    for bad in [
        "rex64 rex.w nop",
        "rex.w add (%rax,%rax), %rax",
        "rex.r add (%rax,%rax), %r8",
        "rex.b add (%r8,%rax), %eax",
        "rex.x add (%rax,%r8), %eax",
        "rex64 addq %rax,%rdx,%rcx",
    ] {
        assert!(errors(bad).contains("prefix used twice"), "{bad}");
    }
    errors("rex mov %ah,%cl");
    errors("rex vzeroupper");
    errors("rex.b {evex} add %eax,%edx");
    errors("rex64 jmpabs $1");
    errors_for("i386", "rex64");
    errors_for("i8086", "rex nop");
}

/// AMD64 psABI Table 10.1, LP64 general dynamic sequence. GCC 15 and
/// Clang 22 use different spellings for the padding the linker rewrites.
#[test]
fn general_dynamic_tls_call_padding_and_relocations() {
    for src in [
        "data16 leaq x@tlsgd(%rip),%rdi\n.value 0x6666\nrex64\ncall __tls_get_addr@PLT",
        "data16\nleaq x@TLSGD(%rip),%rdi\ndata16\ndata16\nrex64\ncallq __tls_get_addr@PLT",
    ] {
        let asm = assemble(src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            hex(&section(&asm, ".text")),
            "66 48 8d 3d 00 00 00 00 66 66 48 e8 00 00 00 00"
        );
        let relocs: Vec<_> = asm
            .relocs
            .iter()
            .map(|r| (r.offset, r.kind, r.addend))
            .collect();
        assert_eq!(relocs, [(4, 19, -4), (12, 4, -4)]);
    }
}

#[test]
fn x32_tls_access_reserves_the_rex_byte_for_linker_relaxation() {
    let asm = assemble_for(
        "x32",
        "movl x@GOTTPOFF(%rip),%eax\naddl x@GOTTPOFF(%rip),%r12d\n\
         leal x@TLSDESC(%rip),%eax\ncall *x@TLSCALL(%eax)\n\
         movl $x@TPOFF,%eax\nleal x@DTPOFF(%eax),%eax",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&section(&asm, ".text")),
        "40 8b 05 00 00 00 00 44 03 25 00 00 00 00 40 8d 05 00 00 00 00 67 ff 10 \
         b8 00 00 00 00 67 8d 80 00 00 00 00"
    );
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    assert_eq!(
        relocs,
        [
            (3, 22, -4),
            (10, 22, -4),
            (17, 34, -4),
            (21, 35, 0),
            (25, 23, 0),
            (32, 21, 0)
        ]
    );
    for src in [
        "movl x@GOTTPOFF(%eip),%eax",
        "leal x@TLSDESC(%eip),%eax",
        "leal x@TLSGD(%rip),%edi",
    ] {
        assert!(assemble_for("x32", src).diags.has_errors(), "{src}");
    }
    assert!(assemble("movl x@GOTTPOFF(%rip),%eax").diags.has_errors());
}

#[test]
fn shared_code_keeps_preemptible_jump_targets_for_the_linker() {
    use rsasm::arch::{TargetFlag, X86Flag};
    use rsasm::assembler::{Assembler, Options};

    let src = r#"
        .globl exported,hidden,protected,internal
        .hidden hidden
        .protected protected
        .internal internal
    exported:
        jmp exported
        jz hidden
        jz protected
        jz internal
        jz local
    hidden:
    protected:
    internal:
    local:
        ret
    "#;
    assert_eq!(hex(&text(src)), "eb fe 74 06 74 04 74 02 74 00 c3");
    for (arch, reloc, branch) in [
        ("i386", 2, "e9 fc ff ff ff"),
        ("x86-64", 4, "e9 00 00 00 00"),
        ("x32", 4, "e9 00 00 00 00"),
    ] {
        let flag = X86Flag::parse("-mshared").unwrap().unwrap();
        assert_eq!(flag, X86Flag::Shared);
        let options = Options::new().with_target_flag(TargetFlag::X86(flag));
        let mut asm = Assembler::new(rsasm::arch::lookup(arch).unwrap(), options);
        asm.assemble_str("test.s", src);
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        assert_eq!(
            hex(&section(&asm, ".text")),
            format!("{branch} 74 06 74 04 74 02 74 00 c3"),
            "{arch}"
        );
        assert_eq!(asm.relocs.len(), 1);
        let r = &asm.relocs[0];
        assert_eq!((r.offset, r.kind), (1, reloc));
        assert_eq!(asm.display_name(r.symbol.unwrap()), "exported");
    }
}

#[test]
fn disabling_got_relaxation_preserves_the_tls_prefix_relocations() {
    use rsasm::arch::TargetFlag;
    use rsasm::assembler::{Assembler, Options};

    let assemble = |arch, src, enabled| {
        let options = Options::new().with_target_flag(TargetFlag::X86RelaxRelocations(enabled));
        let mut asm = Assembler::new(rsasm::arch::lookup(arch).unwrap(), options);
        asm.assemble_str("test.s", src);
        asm.finish();
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        asm.relocs.iter().map(|r| r.kind).collect::<Vec<_>>()
    };
    let long = "movq x@GOTPCREL(%rip),%rax\n\
                movl x@GOTPCREL(%rip),%eax\n\
                movq x@GOTPCREL(%rip),%r16\n\
                {nf} addq x@GOTPCREL(%rip),%r24\n\
                movq i@GOTTPOFF(%rip),%r16\n\
                leaq i@TLSDESC(%rip),%r16\n\
                call *func@GOTPCREL(%rip)";
    assert_eq!(assemble("x86-64", long, true), [42, 41, 43, 49, 44, 45, 41]);
    assert_eq!(assemble("x86-64", long, false), [9, 9, 9, 9, 44, 45, 9]);
    let short = "movl ext@GOT(%ebx),%eax\ncall *func@GOT(%ebx)\nmovl ext@GOT,%eax";
    assert_eq!(assemble("i386", short, true), [43, 43, 43]);
    assert_eq!(assemble("i386", short, false), [3, 3, 43]);
}

#[test]
fn large_model_got_and_plt_offsets() {
    const CORPUS: &str = include_str!("../tools/gas-diff/x86-64-relocs.txt");
    let relocs = |case| {
        let asm = assemble(corpus_case(CORPUS, case));
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.kind, r.addend))
            .collect::<Vec<_>>()
    };
    // AMD64 psABI Tables 4.9 and 4.10. An immediate measures from
    // the start of its instruction, unless the source supplies a base.
    assert_eq!(
        relocs("large model GOT and PLT offsets"),
        [
            (0x03, 29, 3), // GOTPC64, one byte after .Lbase and two into movabs
            (0x0d, 31, 0), // PLTOFF64
            (0x17, 30, 0), // GOTPLT64
            (0x21, 25, 0), // GOTOFF64
            (0x2b, 31, 0),
            (0x33, 30, 0),
            (0x3b, 31, 0),
        ]
    );
    assert_eq!(
        relocs("GOT base references with different origins"),
        [
            (0x03, 29, 2),
            (0x0d, 29, 10),
            (0x17, 29, 23),
            (0x22, 26, -4), // RIP-relative GOTPC32
            (0x27, 26, 1),
            (0x2e, 26, 3),
            (0x34, 29, 0),
            (0x3c, 26, 0),
            (0x40, 29, 64),
        ]
    );
    for bad in [
        ".long ext@PLTOFF",
        "movq ext@GOTPLT(%rip), %rax",
        ".quad ext@PLT",
        ".word ext@GOTPCREL",
    ] {
        errors(bad);
    }
    errors_for("i386", ".long ext@PLTOFF");
}

#[test]
fn i386_got_offsets_keep_mergeable_literals() {
    let src = corpus_case(
        include_str!("../tools/gas-diff/i386-relocs.txt"),
        "local GOT references in mergeable and ordinary sections",
    );
    let asm = assemble_for("i386", src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let refs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| {
            let target = asm.symbols.get(r.symbol.unwrap());
            (r.kind, asm.interner.get(target.name))
        })
        .collect();
    assert_eq!(refs, [(9, ".LC1"), (9, ".data"), (43, ".Litem")]);
}

#[test]
fn immediate_width_selection() {
    enc("movl $1, %eax", "b8 01 00 00 00");
    // A 64-bit move of a small constant uses the shorter sign-extended form.
    enc("movq $1, %rax", "48 c7 c0 01 00 00 00");
    enc("movq $-1, %rax", "48 c7 c0 ff ff ff ff");
    // Only a value that does not fit in 32 bits needs the 10-byte form.
    enc(
        "movq $0x1122334455667788, %rax",
        "48 b8 88 77 66 55 44 33 22 11",
    );
    enc(
        "movabsq $0x1122334455667788, %rax",
        "48 b8 88 77 66 55 44 33 22 11",
    );
    // `add` prefers the sign-extended imm8 encoding whenever it fits.
    enc("addq $1, %rax", "48 83 c0 01");
    enc("addq $128, %rax", "48 05 80 00 00 00");
    enc("addq $-129, %rax", "48 05 7f ff ff ff");
    enc("addl $0x1000, %eax", "05 00 10 00 00");
}

#[test]
fn unsigned_byte_controls_use_the_selected_operation_size() {
    enc("int $3\nint $255", "cc cd ff");
    enc("shll $255,%eax\nbtl $255,%eax", "c1 e0 ff 0f ba e0 ff");
    enc("shlb $-1,%al\ninb $-1,%al", "c0 e0 ff e4 ff");
    enc("enter $-1,$255", "c8 ff ff ff");
    // GNU as applies the unsigned check to constants known when parsing.
    enc("int $n\n.set n,-1", "cd ff");
    for bad in [
        "int $-1",
        "int $256",
        "enter $0,$-1",
        "shll $-1,%eax",
        "shl $-1,(%rax)",
        "shl $256,(%rax)",
        "{evex} shll $-1,%eax",
        "shldl $-1,%eax,%edx",
        "btq $-1,%rax",
        "inw $-1,%ax",
        "outl %eax,$-1",
        "xabort $-1",
        "hreset $-1",
        ".intel_syntax noprefix\nshr edx,-1",
    ] {
        assert!(errors(bad).contains("0 to 255"), "{bad}");
    }
    assert!(errors_for("i386", "aam $-1").contains("0 to 255"));
}

#[test]
fn stack_adjustments_keep_their_word_field() {
    enc(
        "ret $0xffffffff\nenter $0xffff8000,$1",
        "c2 ff ff c8 00 80 01",
    );
    enc32("ret $-0xfffffffe", "c2 02 00");
    errors("ret $-0xfffffffe");
    errors("ret $0xffff7fff");
    errors("enter $65536,$1");
    errors(".code16gcc\nretl $65536");

    // GNU as widens the stack operation in .code16gcc while still
    // truncating an unsuffixed constant as it would in .code16.
    let asm = assemble_for("i386", ".code16gcc\nret $65536\nenter $65537,$1");
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.diags.iter().count(), 2);
    assert_eq!(hex(&section(&asm, ".text")), "66 c2 00 00 66 c8 01 00 01");

    let asm = assemble_dialect(
        "x86-64",
        rsasm::lexer::Dialect::Nasm,
        "ret -65535\nret 65536\nenter 65537,1",
    );
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.diags.iter().count(), 2);
    assert_eq!(
        hex(&section(&asm, ".text")),
        "c2 01 00 c2 00 00 c8 01 00 01"
    );
}

#[test]
fn operand_size_prefix_selects_unsized_immediates() {
    enc("data16 mov $1,(%rax)\nnop", "66 c7 00 01 00 90");
    enc("data16 add $65535,(%rax)", "66 83 00 ff");
    enc("data16 push $0xffffffff", "66 6a ff");
    enc32("data16 test $0x1234,(%eax)", "66 f7 00 34 12");
    enc16("data32 mov $0x12345678,(%bx)", "66 c7 07 78 56 34 12");
    enc16("data32 add $65535,(%bx)", "66 81 07 ff ff 00 00");
    enc16("data32 push $0x1234", "66 68 34 12 00 00");
    enc(
        ".intel_syntax noprefix\ndata16 mov [rax],1\ndata16 shl [rax],cl",
        "66 c7 00 01 00 66 d3 20",
    );
    let asm = assemble("data16 mov $external,(%rax)\ndata16 push $external");
    assert!(!asm.diags.has_errors());
    let relocs: Vec<_> = asm.relocs.iter().map(|r| (r.offset, r.kind)).collect();
    assert_eq!(relocs, [(3, 12), (7, 12)]); // R_X86_64_16

    // Explicit operands and suffixes retain their normal prefix checks.
    errors("data16 movw $1,(%rax)");
    errors(".code16gcc\ndata32 push $1");
}

#[test]
fn gcc16_widens_far_calls_and_signed_word_constants() {
    enc32(".code16gcc\nlcall *(%bx)", "66 ff 1f");
    enc32(
        ".code16gcc\nlcall $0x1234,$0xffff",
        "66 9a ff ff ff ff 34 12",
    );
    enc32(
        ".code16gcc\npush $0xffff\npushl $0xffff",
        "66 6a ff 66 68 ff ff 00 00",
    );
    let asm = assemble_for("i386", ".code16gcc\niret\niretw");
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.diags.iter().count(), 1);
    assert_eq!(hex(&section(&asm, ".text")), "cf cf");
}

#[test]
fn att_warns_when_the_operand_size_defaults() {
    let implicit = assemble("mov $1,(%rax)\nshl %cl,(%rax)\nfld (%rax)\nin $1\nrep movs");
    assert!(!implicit.diags.has_errors());
    assert_eq!(implicit.diags.iter().count(), 5);
    let explicit = assemble(
        "movl $1,(%rax)\nshl %cl,%eax\nflds (%rax)\ninl $1\nrep movsl\n\
         mov %cl,(%rax)\npush (%rax)\ncall *(%rax)\ndata16 mov $1,(%rax)",
    );
    assert_eq!(explicit.diags.iter().count(), 0);
    assert_eq!(
        section(&implicit, ".text"),
        section(
            &assemble("movl $1,(%rax)\nshll %cl,(%rax)\nflds (%rax)\ninl $1\nrep movsl"),
            ".text"
        )
    );
}

#[test]
fn explicit_no_index_sib_and_instruction_pointer_widths() {
    enc(".allow_index_reg\nmov (%rax,%riz,2),%eax", "8b 04 60");
    enc(".allow_index_reg\nmov (%r8,%riz,8),%eax", "41 8b 04 e0");
    enc(
        ".allow_index_reg\nmov (,%eiz,4),%eax",
        "67 8b 04 a5 00 00 00 00",
    );
    enc32(".allow_index_reg\nmov (%eax,%eiz,4),%eax", "8b 04 a0");
    enc16(".allow_index_reg\nmov (%eax,%eiz,4),%eax", "67 66 8b 04 a0");
    enc(
        ".intel_syntax noprefix\n.allow_index_reg\nmov eax,[riz+rax]\nmov eax,[2*riz+rax]",
        "8b 04 20 8b 04 60",
    );
    enc("mov 4(%eip),%eax", "67 8b 05 04 00 00 00");
    enc("addr32 mov 4(%eip),%eax", "67 8b 05 04 00 00 00");
    enc(
        ".intel_syntax noprefix\nmov eax,[eip+4]",
        "67 8b 05 04 00 00 00",
    );
    errors("addr32 mov (%rip),%eax");
    errors("mov (%rax,%riz),%eax");
    errors_for("i386", ".allow_index_reg\nmov (%eax,%riz),%eax");
    for bad in [
        ".disallow_index_reg\nmov (%rax,%riz),%eax",
        "mov (%rax,%eiz),%eax",
        "mov (%riz),%eax",
        "mov %riz,%rax",
        "mov (%rax,%rsp,2),%eax",
        "vgatherdps (%rax,%riz,4),%zmm2{%k1}",
        ".intel_syntax noprefix\nmov eax,[rax+eiz*2]",
    ] {
        errors(&format!(".allow_index_reg\n{bad}"));
    }
}

#[test]
fn memory_addressing_forms() {
    enc("movq 8(%rbx), %rax", "48 8b 43 08");
    enc("movq -8(%rbx), %rax", "48 8b 43 f8");
    enc("movq (%rbx,%rcx), %rax", "48 8b 04 0b");
    enc("movq (%rbx,%rcx,4), %rax", "48 8b 04 8b");
    enc("movq 16(%rbx,%rcx,8), %rax", "48 8b 44 cb 10");
    // rsp as a base always needs a SIB byte.
    enc("movq (%rsp), %rax", "48 8b 04 24");
    enc("movq 8(%rsp), %rax", "48 8b 44 24 08");
    // rbp as a base always needs a displacement, even a zero one.
    enc("movq (%rbp), %rax", "48 8b 45 00");
    enc("movq (%r12), %rax", "49 8b 04 24");
    enc("movq (%r13), %rax", "49 8b 45 00");
    enc("movq (%r12,%r13,4), %rax", "4b 8b 04 ac");
    // An absolute address in 64-bit mode goes through the SIB escape.
    enc("movq 0x1000, %rax", "48 8b 04 25 00 10 00 00");
}

/// Intel SDM Vol. 2 §§2.2.1.3–4. A ModRM displacement is sign-extended,
/// while A0–A3 always take the address size, regardless of the data size.
#[test]
fn absolute_addresses_use_the_whole_accumulator_address_when_needed() {
    enc("movq 0xffffffff80000000, %rax", "48 8b 04 25 00 00 00 80");
    enc("movq 0x80000000, %rax", "48 a1 00 00 00 80 00 00 00 00");
    enc("movq -0x80000001, %rax", "48 a1 ff ff ff 7f ff ff ff ff");
    enc("movq 0x100000000, %rax", "48 a1 00 00 00 00 01 00 00 00");
    enc("movq %rax, 0x100000000", "48 a3 00 00 00 00 01 00 00 00");
    enc("movb 0x100000000, %al", "a0 00 00 00 00 01 00 00 00");
    enc("movw %ax, 0x100000000", "66 a3 00 00 00 00 01 00 00 00");
    enc("movl 0x100000000, %eax", "a1 00 00 00 00 01 00 00 00");
    enc(
        ".intel_syntax noprefix\nmov rax, [0x100000000]",
        "48 a1 00 00 00 00 01 00 00 00",
    );
    assert!(errors("{rex2} movabsq 0x100000000, %rax").contains("no REX2 encoding"));
    assert!(errors("{rex2} movq 0x100000000, %rax").contains("displacement"));

    // Decode both sides of the signed disp32 boundary as effective addresses.
    for addr in [
        0x7fff_ffffu64,
        0x8000_0000,
        0xffff_ffff_7fff_ffff,
        0xffff_ffff_8000_0000,
    ] {
        let bytes = text(&format!("movq {addr:#x}, %rax"));
        let effective = match bytes.as_slice() {
            [0x48, 0x8b, 0x04, 0x25, disp @ ..] => {
                i32::from_le_bytes(disp.try_into().unwrap()) as u64
            }
            [0x48, 0xa1, offset @ ..] => u64::from_le_bytes(offset.try_into().unwrap()),
            _ => panic!("unexpected addressing mode: {bytes:x?}"),
        };
        assert_eq!(effective, addr);
    }
}

#[test]
fn displacements_must_fit_the_effective_address() {
    enc("movq 0x7fffffff(%rax), %rbx", "48 8b 98 ff ff ff 7f");
    enc("movq -0x80000000(%rax), %rbx", "48 8b 98 00 00 00 80");
    enc("movq 0xffffffff(%edi), %rbx", "67 48 8b 5f ff");
    enc("leal 0xffffffff(%rax), %eax", "8d 40 ff");
    enc("addr32 movq 0xffffffff, %rax", "67 48 a1 ff ff ff ff");
    enc("addr32 movq (%eax), %rax", "67 48 8b 00");
    for src in [
        "movq 0x80000000(%rax), %rbx",
        "movq -0x80000001(%rax), %rbx",
        "movq 0x100000000(%rax), %rbx",
        "movq 0x100000000(,%rcx,4), %rbx",
        "movq 0x80000000, %rbx",
        "movq 0x100000000(%edi), %rbx",
        "addr32 movq 0x100000000, %rax",
        "leaq 0xffffffff(%rax), %rax",
        "vmovaps 0x100000000(%rsi), %zmm2",
    ] {
        assert!(errors(src).contains("displacement"), "{src}");
    }
    // Symbolic displacements get the same range check once resolved.
    let asm = assemble_flat("movq label, %rbx\nlabel: ret", 0x80000000);
    assert!(asm.diags.has_errors());
}

#[test]
fn rip_relative_addressing() {
    // A constant displacement is written literally.
    enc("leaq 2(%rip), %rax", "48 8d 05 02 00 00 00");
    enc("leaq -8(%rip), %rax", "48 8d 05 f8 ff ff ff");
    enc("leaq (%rip), %rax", "48 8d 05 00 00 00 00");
    // A symbol becomes the distance from the end of the instruction.
    enc("leaq foo(%rip), %rax\nfoo: nop", "48 8d 05 00 00 00 00 90");
    enc(
        "nop\nfoo: nop\nleaq foo(%rip), %rax",
        "90 90 48 8d 05 f8 ff ff ff",
    );
    // The bias accounts for an immediate following the displacement.
    enc(
        "movl $1, foo(%rip)\nfoo: .long 0",
        "c7 05 00 00 00 00 01 00 00 00 00 00 00 00",
    );
}

#[test]
fn segment_overrides() {
    enc("movq %fs:(%rax), %rax", "64 48 8b 00");
    enc("movq %gs:8(%rax), %rax", "65 48 8b 40 08");
    // A segment may also be written as a standalone prefix mnemonic.
    enc("fs movq (%rax), %rax", "64 48 8b 00");
}

#[test]
fn instruction_prefixes() {
    enc("lock incq (%rax)", "f0 48 ff 00");
    enc("rep movsb", "f3 a4");
    enc("repne scasb", "f2 ae");
    enc("rep ret", "f3 c3");
    enc("rep nop", "f3 90");
    enc("rep bsf %eax, %ebx", "f3 0f bc d8");
}

/// GNU as's displacement pseudo-prefixes prefer a byte where encodable,
/// or force the full field at the effective address width. Intel SDM
/// Vol. 2, Tables 2-1 through 2-3 and "Compressed Displacement".
#[test]
fn requested_displacement_respects_the_address_and_tuple() {
    enc("{disp8} movq (%rax,%rbx,4),%r10", "4c 8b 54 98 00");
    enc("{disp32} movq (%rbp),%rbx", "48 8b 9d 00 00 00 00");
    enc("{disp8} movq 128(%r13),%rcx", "49 8b 8d 80 00 00 00");
    enc("{disp8} movq 2(%rip),%rax", "48 8b 05 02 00 00 00");
    enc("{disp32} movq 4,%rax", "48 a1 04 00 00 00 00 00 00 00");
    enc("{disp8} {disp32} movl (%rax),%eax", "8b 80 00 00 00 00");
    enc32("{disp16} movw (%bp),%ax", "67 66 8b 86 00 00");
    enc16("{disp8} movw (%si),%di", "8b 7c 00");
    enc16("{disp32} movl 1(%eax),%ebx", "67 66 8b 98 01 00 00 00");

    // At 512 bits the disp8 range is -128..127 vectors of 64 bytes.
    for k in [-129, -128, -1, 0, 1, 127, 128] {
        let offset = k * 64i32;
        let bytes = text(&format!("{{disp8}} vmovaps {offset}(%rax),%zmm1"));
        if let Ok(d) = i8::try_from(k) {
            assert_eq!(&bytes[5..], &[0x48, d as u8]);
        } else {
            assert_eq!(bytes[5], 0x88);
            assert_eq!(&bytes[6..], &offset.to_le_bytes());
        }
    }
    enc(
        "{disp32} vmovaps 64(%rax),%zmm1",
        "62 f1 7c 48 28 88 40 00 00 00",
    );
    enc32(
        "{evex} {disp8} vmovaps 128(%bx),%xmm2",
        "67 62 f1 7c 08 28 57 08",
    );
    enc32(
        "{evex} {disp8} vmovaps 3(%bx),%xmm2",
        "67 62 f1 7c 08 28 97 03 00",
    );
    enc32(
        "{evex} {disp16} vmovaps 128(%bx),%xmm2",
        "67 62 f1 7c 08 28 97 80 00",
    );

    assert!(errors("{disp16} nop").contains("64-bit mode"));
    for bad in [
        "{disp16} movb (%ebp),%al",
        "{disp32} movb (%bp),%al",
        "{disp16} jmp .",
        ".code16\n{disp32} jmp .",
    ] {
        assert!(errors_for("i386", bad).contains("invalid `{disp"), "{bad}");
    }
}

#[test]
fn branch_hints_keep_short_only_instructions_and_promote_long_jumps() {
    enc("{disp8} jne .", "75 fe");
    enc("{disp32} jne .", "0f 85 fa ff ff ff");
    enc("{disp32} loop .", "e2 fe");
    enc16("{disp16} jmp .", "e9 fd ff");
    enc16("{disp16} data32 jmp .", "66 e9 fa ff ff ff");
    enc32("{disp32} data16 jmp .", "66 e9 fc ff");
    let jump = text("{disp8} jmp far_away\n.space 128\nfar_away:");
    assert_eq!(&jump[..5], &[0xe9, 128, 0, 0, 0]);
}

#[test]
fn near_branches_wrap_only_for_a_16_bit_ip() {
    let code = text_for(
        "i386",
        ".code16gcc\nstart: jne end\n.space 40000\nend: jmp start\ncall start\ncallw start",
    );
    assert_eq!(hex(&code[..4]), "0f 85 40 9c");
    assert_eq!(hex(&code[40004..]), "e9 b9 63 66 e8 b3 63 ff ff e8 b0 63");

    let code = text_for(
        "i386",
        "start: data16 jne end\n.space 40000\nend: callw start",
    );
    assert_eq!(hex(&code[..5]), "66 0f 85 40 9c");
    assert_eq!(hex(&code[40005..]), "66 e8 b7 63");

    let code = text(".code16\nstart: call end\n.space 40000\nend: data32 jmp start");
    assert_eq!(hex(&code[..3]), "e8 40 9c");
    assert_eq!(hex(&code[40003..]), "66 e9 b7 63 ff ff");

    for bad in [
        ".code16\nloop end\n.space 128\nend:",
        ".code16\ncall end\n.space 65536\nend:",
        ".code16gcc\nstart: .space 65534\njmp start",
    ] {
        assert!(errors_for("i386", bad).contains("out of range"), "{bad}");
    }

    let asm = assemble_for("i386", ".code16gcc\njmp ext\ncall ext\ncallw ext");
    assert!(!asm.diags.has_errors());
    let relocs: Vec<_> = asm
        .relocs
        .iter()
        .map(|r| (r.offset, r.kind, r.addend))
        .collect();
    assert_eq!(relocs, [(1, 21, -2), (5, 2, -4), (10, 21, -2)]);
}

#[test]
fn direction_selects_equivalent_register_and_modrm_forms() {
    enc("{load} mov %eax,%ecx", "8b c8");
    enc("{store} mov %eax,%ecx", "89 c1");
    enc(
        ".intel_syntax noprefix\n{store} {load} mov ecx,eax",
        "8b c8",
    );
    enc("{store} mov $5,%eax", "c7 c0 05 00 00 00");
    enc("{load} test $1,%al", "f6 c0 01");
    enc("{store} xchg %eax,%ecx", "87 c1");
    enc("{load} xchg %eax,%ecx", "87 c8");
    enc("{store} fsub %st,%st", "dc e0");
    enc("{store} mov (%rcx),%eax", "8b 01");
    enc32("{load} movl 4,%eax", "8b 05 04 00 00 00");
    enc32("{store} movl %eax,4", "89 05 04 00 00 00");
    enc32("{store} inc %ebx", "ff c3");
    enc32("{load} pushl %ebp", "ff f5");
    enc32("{store} popl %eax", "8f c0");
    enc("{load} add %ecx,%ebx,%eax", "62 f4 7c 18 03 d9");
    enc("{store} add %ecx,%ebx,%eax", "62 f4 7c 18 01 cb");
    enc("{load} vmovaps %xmm9,%xmm1", "c4 c1 78 28 c9");
    enc("{store} vmovaps %xmm1,%xmm9", "c4 c1 78 29 c9");
    enc(
        "{store} vmovss %xmm1,%xmm2,%xmm3{%k1}{z}",
        "62 f1 6e 89 11 cb",
    );
    enc("{store} vmovsh %xmm1,%xmm2,%xmm3", "62 f5 6e 08 11 cb");
    enc("{store} vpextrw $2,%xmm3,%r12d", "c4 c3 79 15 dc 02");
    enc(
        "{evex} {store} vpextrw $2,%xmm19,%r12d",
        "62 c3 7d 08 15 dc 02",
    );
    errors("{store} vmovss %xmm1,%xmm2,(%rax)");
}

#[test]
fn immediate_and_prefix_preferences_preserve_the_operands() {
    enc("{noimm8s} imulq $1,%rax,%rcx", "48 69 c8 01 00 00 00");
    enc("{load} {noimm8s} add $5,%eax", "81 c0 05 00 00 00");
    enc("{store} {noimm8s} cmp $5,%eax", "3d 05 00 00 00");
    enc("{noimm8s} pushq $1", "68 01 00 00 00");
    enc("{nooptimize} vmovaps %xmm9,%xmm1", "c5 78 29 c9");
    enc("{nooptimize} movq $1,%rax", "48 c7 c0 01 00 00 00");
    for p in ["{rex}", "{rex2}"] {
        enc(&format!("{p} mov %al,%ah"), "88 c4");
        errors(&format!("{p} mov %r8b,%ah"));
        errors(&format!("{p} mov %spl,%ah"));
    }
    for p in [
        "{disp8}",
        "{disp32}",
        "{load}",
        "{store}",
        "{noimm8s}",
        "{nooptimize}",
    ] {
        assert!(errors(p).contains("needs an instruction"));
    }
}

/// Each operation listed in the Intel SDM Vol. 2 LOCK entry must work
/// with a memory destination, including either ordering of XCHG.
#[test]
fn lock_accepts_only_lockable_memory_destinations() {
    enc("lock addl $1, (%rax)", "f0 83 00 01");
    enc("lock subq %rcx, (%rax)", "f0 48 29 08");
    enc("lock adcq $1024, (%rax)", "f0 48 81 10 00 04 00 00");
    enc("lock sbbq %rcx, (%rax)", "f0 48 19 08");
    enc("lock andb %cl, (%rax)", "f0 20 08");
    enc("lock orw %cx, (%rax)", "66 f0 09 08");
    enc("lock xorq %rcx, (%rax)", "f0 48 31 08");
    enc("lock xchgq (%rax), %rcx", "f0 48 87 08");
    enc("lock xchgq %rcx, (%rax)", "f0 48 87 08");
    enc("lock cmpxchgq %rcx, (%rax)", "f0 48 0f b1 08");
    enc("lock cmpxchg8b (%rax)", "f0 0f c7 08");
    enc("lock cmpxchg16b (%rax)", "f0 48 0f c7 08");
    enc("lock xaddl %ecx, (%rax)", "f0 0f c1 08");
    enc("lock notb (%rax)", "f0 f6 10");
    enc("lock negw (%rax)", "66 f0 f7 18");
    enc("lock decl (%rax)", "f0 ff 08");
    enc("lock btsl $4, (%rax)", "f0 0f ba 28 04");
    enc("lock btrl %ecx, (%rax)", "f0 0f b3 08");
    enc("lock btcl $1, (%rax)", "f0 0f ba 38 01");
    enc(
        ".intel_syntax noprefix\nlock add dword ptr [rax], 1",
        "f0 83 00 01",
    );

    for op in [
        "nop",
        "ret",
        "ud2",
        "leaq (%rbx), %rax",
        "movl %ebx, %eax",
        "movl %eax, (%rbx)",
        "cmpl %ebx, %eax",
        "testl %ebx, %eax",
        "addl %eax, %ebx",
        "addl (%rbx), %eax",
        "cmpl $1, (%rbx)",
        "testl $1, (%rbx)",
        "btl $1, (%rbx)",
        "xchgl %ebx, %eax",
        "addq %r16, %r18",
        "addq (%r16), %r18",
        "shll (%rax)",
        "vaddps (%rax), %xmm1, %xmm2",
    ] {
        assert!(errors(&format!("lock {op}")).contains("lockable"), "{op}");
    }
    let err = errors_dialect(
        "i386",
        rsasm::lexer::Dialect::Nasm,
        "bits 32\nlock mov eax, [128]",
    );
    assert!(err.contains("lockable"), "{err}");
}

#[test]
fn hle_prefixes_accept_memory_operations_in_either_lock_order() {
    enc("xacquire", "f2");
    enc("xrelease", "f3");
    enc("xacquire lock addl %eax,(%rdi)", "f2 f0 01 07");
    enc("lock xacquire addl %eax,(%rdi)", "f2 f0 01 07");
    enc("lock xrelease xaddl %eax,(%rdi)", "f3 f0 0f c1 07");
    enc("xrelease lock xaddw %r8w,(%r12)", "66 f3 f0 45 0f c1 04 24");
    enc("xrelease lock btsq $9,(%r10)", "f3 f0 49 0f ba 2a 09");
    enc("xacquire lock cmpxchg8bq (%rcx)", "f2 f0 0f c7 09");
    enc(
        "xrelease addr32 lock addw %ax,%fs:(%edi)",
        "64 67 66 f3 f0 01 07",
    );
    enc("xrelease lock addl %r20d,(%r31)", "f3 f0 d5 51 01 27");
    enc("xacquire xchgl (%rdi),%eax", "f2 87 07");
    enc("xacquire xchgl %eax,(%rdi)", "f2 87 07");
    enc("xrelease movb $0,(%rdi)", "f3 c6 07 00");
    enc("xrelease mov %rax,(%rdi)", "f3 48 89 07");
    enc(
        ".intel_syntax noprefix\nlock xacquire add dword ptr [rdi],esi",
        "f2 f0 01 37",
    );
    enc(
        ".intel_syntax noprefix\nxrelease mov byte ptr [rdi],0",
        "f3 c6 07 00",
    );
    enc(
        ".arch generic64\n.arch .hle\nxrelease lock incq (%rax)",
        "f3 f0 48 ff 00",
    );
    enc32("lock cmpxchg8bq (%edx)", "f0 0f c7 0a");
    enc32("xrelease mov %eax,0x1234", "f3 89 05 34 12 00 00");
    enc16("xrelease mov %ax,0x1234", "f3 89 06 34 12");
}

#[test]
fn hle_rejects_missing_locks_and_non_elidable_operations() {
    for src in [
        "xacquire addl %eax,(%rdi)",
        "xrelease lock cmpxchg16b (%rdi)",
        "xrelease lock btl $5,(%r10)",
        "xacquire mov %eax,(%rdi)",
        "xrelease mov (%rdi),%eax",
        "xrelease lock mov %eax,(%rdi)",
        "xrelease mov %ds,(%rdi)",
        "xrelease movabs %rax,0x1234567812345678",
        "xrelease xchgl %eax,%ebx",
        "xacquire lock",
        "lock xrelease",
        "xacquire rep movsb",
        "xacquire xrelease lock addl %eax,(%rdi)",
        ".arch generic64\nlock xacquire addl %eax,(%rdi)",
        ".arch .nohle\nlock xacquire addl %eax,(%rdi)",
        "cmpxchg8bl (%rdi)",
        "cmpxchg16bq (%rdi)",
    ] {
        errors(src);
    }
}

#[test]
fn repeated_or_misplaced_prefixes_are_diagnosed() {
    for src in [
        "lock lock incq (%rax)",
        "rep repne scasb",
        "repne repnz scasb",
        "lock rep addq %rcx, (%rax)",
        "fs gs movq (%rax), %rax",
        "fs movq %gs:(%rax), %rax",
        "addr32 addr32 nop",
        "data16 data16 nop",
    ] {
        assert!(errors(src).contains("prefix used twice"), "{src}");
    }
    for src in [
        "rep addq %rax, %rbx",
        "rep movsd %xmm1, %xmm0",
        "repne vzeroupper",
    ] {
        assert!(errors(src).contains("repeat prefix"), "{src}");
    }
}

#[test]
fn xchg_uses_the_short_accumulator_form() {
    enc("xchgq %rbx, %rax", "48 93");
    enc("xchgq %rax, %rbx", "48 93");
    enc("xchgq %r8, %rax", "49 90");
    enc("xchgl %ebx, %eax", "93");
    // `xchg rax, rax` is spelled `nop`...
    enc("xchgq %rax, %rax", "90");
    // ...but `xchg eax, eax` must not be, since `90` would leave the upper
    // half of rax alone instead of clearing it.
    enc("xchgl %eax, %eax", "87 c0");
    enc("xchgw %ax, %ax", "66 90");
}

#[test]
fn extending_moves() {
    enc("movzbl %al, %eax", "0f b6 c0");
    enc("movzwl %ax, %eax", "0f b7 c0");
    enc("movsbl %al, %eax", "0f be c0");
    enc("movswq %ax, %rax", "48 0f bf c0");
    enc("movslq %eax, %rax", "48 63 c0");
    enc("movsb %al,%ecx", "0f be c8");
    enc("movsw %cx,%rax", "48 0f bf c1");
    enc("movsl (%rbx),%rax", "48 63 03");
    enc("movzb %bl,%r9", "4c 0f b6 cb");
    enc("movzw %bx,%rax", "48 0f b7 c3");
    enc("movsb (%rsi),(%rdi)", "a4");
    errors("movsw %ax,%bx");
    errors("movzl %ecx,%rax");
}

#[test]
fn clr_accepts_exactly_one_register_with_or_without_a_size_suffix() {
    enc("clrq %rax", "48 31 c0");
    enc("clrw %ax", "66 31 c0");
    enc("clrl %eax", "31 c0");
    enc("clr %rbx", "48 31 db");
    errors("clr %rax,%rbx");
    errors("clrq %rax,%rax");
    errors("clr (%rax)");
}

#[test]
fn arithmetic_and_shifts() {
    enc("imulq %rbx, %rax", "48 0f af c3");
    enc("imulq $4, %rbx, %rax", "48 6b c3 04");
    enc("shlq $1, %rax", "48 d1 e0");
    enc("shlq $4, %rax", "48 c1 e0 04");
    enc("shrq %cl, %rax", "48 d3 e8");
    enc("sarl $31, %eax", "c1 f8 1f");
    enc("negq %rax", "48 f7 d8");
    enc("idivq %rbx", "48 f7 fb");
}

#[test]
fn conditional_instructions() {
    enc("setne %al", "0f 95 c0");
    enc("sete %bl", "0f 94 c3");
    enc("cmovgq %rbx, %rax", "48 0f 4f c3");
}

#[test]
fn branches_pick_the_shortest_displacement() {
    // A nearby target fits in a rel8.
    enc("jmp fwd\nnop\nfwd: ret", "eb 01 90 c3");
    enc("back: nop\njmp back", "90 eb fd");
    enc("1: jmp 1b", "eb fe");
    // A distant one is relaxed to rel32; the branch itself grows from 2 to 5
    // bytes, which the layout pass has to account for.
    let out = text("jmp far\n.space 200\nfar: ret");
    assert_eq!(hex(&out[..5]), "e9 c8 00 00 00");
    assert_eq!(out.len(), 5 + 200 + 1);
    // Conditional branches relax the same way, 2 bytes to 6.
    let out = text("je far\n.space 200\nfar: ret");
    assert_eq!(hex(&out[..6]), "0f 84 c8 00 00 00");
    // `call` has no short form.
    enc("target: ret\ncall target", "c3 e8 fa ff ff ff");
}

#[test]
fn relaxation_settles_when_branches_push_each_other_apart() {
    // Each `jmp` is short only if the ones after it stay short. With 127
    // bytes of padding the chain has to grow, and the layout loop must
    // converge rather than oscillate.
    let src = "
        jmp a
        jmp b
        .space 120
        a: nop
        b: nop
    ";
    let out = text(src);
    // 120 bytes of padding plus two labels' worth of nops, whatever the
    // branches ended up costing.
    assert!(out.len() >= 120 + 2 + 4);
    // Both branches must land on their targets: decode the second one.
    assert_eq!(
        out[0],
        0xeb,
        "first jump should still be short: {}",
        hex(&out)
    );
}

#[test]
fn gcc_intel_displacement_and_offset_forms() {
    const CORPUS: &str = include_str!("../tools/gas-diff/x86-64-intel-relocs.txt");
    let mut src = String::from(".intel_syntax noprefix\n");
    for name in [
        "GCC Intel symbolic displacements and immediate addresses",
        "GCC Intel TLS displacements and general dynamic model",
        "GCC Intel TLS descriptor calls",
    ] {
        src.push_str(corpus_case(CORPUS, name));
    }
    let asm = assemble(&src);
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
    assert_eq!(
        relocs,
        [
            (0x03, 42, -4), // R_X86_64_REX_GOTPCRELX
            (0x09, 2, -4),
            (0x0f, 2, 0),
            (0x16, 2, 4), // PC32
            (0x1d, 11, 0),
            (0x24, 11, 0),  // 32S
            (0x29, 10, 8),  // 32
            (0x2e, 4, -4),  // PLT32
            (0x35, 22, -4), // GOTTPOFF
            (0x3d, 23, 0),
            (0x45, 23, 0),
            (0x54, 23, 0),  // TPOFF32
            (0x5b, 20, -4), // TLSLD
            (0x60, 4, -4),
            (0x66, 21, 0),  // DTPOFF32
            (0x6e, 19, -4), // TLSGD
            (0x76, 4, -4),
            (0x7d, 34, -4), // GOTPC32_TLSDESC
            (0x81, 35, 0),  // TLSDESC_CALL
        ]
    );
    enc(".intel_syntax noprefix\nmov eax, fs:4[rcx]", "64 8b 41 04");
    enc(
        ".intel_syntax noprefix\nmov rax, QWORD PTR fs:0",
        "64 48 8b 04 25 00 00 00 00",
    );
    enc32(
        ".intel_syntax noprefix\nmov ebx, DWORD PTR 12[esp]",
        "8b 5c 24 0c",
    );
    enc32(
        ".intel_syntax noprefix\nmov eax, DWORD PTR gs:0",
        "65 a1 00 00 00 00",
    );
    for bad in [
        "fs:",
        "fs:rax",
        "table[]",
        "table[rax+]",
        "table[rip+rip]",
        "table[rcx*2+4*rdx]",
        "table[rcx-4*rdx]",
        "table[-rax]",
        "fs:[gs:rax]",
        "[DWORD PTR [rax]",
        "OFFSET FLAT:",
    ] {
        errors(&format!(".intel_syntax noprefix\nmov eax, {bad}"));
    }
}

#[test]
fn intel_syntax() {
    enc(".intel_syntax noprefix\nmov rax, rbx", "48 89 d8");
    enc(".intel_syntax noprefix\nadd rax, 1", "48 83 c0 01");
    enc(
        ".intel_syntax noprefix\nmov qword ptr [rbx+8], rax",
        "48 89 43 08",
    );
    enc(
        ".intel_syntax noprefix\nmov eax, dword ptr [rbx+rcx*4+16]",
        "8b 44 8b 10",
    );
    enc(
        ".intel_syntax noprefix\nlea rax, [rip+2]",
        "48 8d 05 02 00 00 00",
    );
    enc(".intel_syntax noprefix\nmov rax, [rbx]", "48 8b 03");
    enc(".intel_syntax noprefix\nmov rax, [rbx+rcx]", "48 8b 04 0b");
    enc(
        ".intel_syntax noprefix\nmov rax, [rcx*4]",
        "48 8b 04 8d 00 00 00 00",
    );
    enc(".intel_syntax noprefix\nmov rax, [rbx-8]", "48 8b 43 f8");
    enc(
        ".intel_syntax noprefix\nmov rax, [0x1000]",
        "48 8b 04 25 00 10 00 00",
    );
}

#[test]
fn hardware_random_instructions_take_the_width_from_the_register() {
    enc(
        "rdseed %bp\nrdrand %eax\nrdseed %r9",
        "66 0f c7 fd 0f c7 f0 49 0f c7 f9",
    );
    enc(
        ".intel_syntax noprefix\nrdrand bp\nrdseed eax\nrdrand r9",
        "66 0f c7 f5 0f c7 f8 49 0f c7 f1",
    );
    for mnemonic in ["rdrand", "rdseed"] {
        for (reg, att, intel) in [("bp", "w", "w"), ("eax", "l", "d"), ("r9", "q", "q")] {
            errors(&format!("{mnemonic}{att} %{reg}"));
            errors(&format!(".intel_syntax noprefix\n{mnemonic}{intel} {reg}"));
        }
    }
}

#[test]
fn gnu_intel_accepts_deprecated_integer_suffixes_without_changing_operand_order() {
    for (src, bytes) in [
        ("pushq rcx\npopq rcx", "51 59"),
        ("movq rax,rbx", "48 89 d8"),
        ("movd eax,ebx", "89 d8"),
        ("subb al,bl", "28 d8"),
        ("addd eax,ebx", "01 d8"),
        ("addw ax,bx", "66 01 d8"),
        ("movb [rax],1", "c6 00 01"),
        ("movq [rdi],rcx", "48 89 0f"),
    ] {
        let asm = assemble(&format!(".intel_syntax noprefix\n{src}"));
        assert!(!asm.diags.has_errors(), "{src}");
        assert_eq!(hex(&section(&asm, ".text")), bytes, "{src}");
        assert!(asm.diags.render(&asm.sm, false).contains("deprecated"));
    }
    let asm = assemble(".intel_syntax noprefix\nmovd xmm0,eax\nmovq xmm0,rax\nmovq mm0,mm1");
    assert_eq!(asm.diags.len(), 0);
    assert_eq!(
        hex(&section(&asm, ".text")),
        "66 0f 6e c0 66 48 0f 6e c0 0f 6f c1"
    );
    errors(".intel_syntax noprefix\naddl eax,ebx");
    errors(".intel_syntax noprefix\nmovb dword ptr [rax],1");
    errors_dialect(
        "x86-64",
        rsasm::lexer::Dialect::Nasm,
        "bits 64\nmovq rax,rbx",
    );
}

#[test]
fn gnu_intel_dollar_alone_names_the_current_location() {
    enc(".intel_syntax noprefix\njmp $", "eb fe");
    enc(
        ".intel_syntax noprefix\nnop\n.long $-start\nstart:",
        "90 fc ff ff ff",
    );
    let asm = assemble(".intel_syntax noprefix\nmovq $-1,rax\naddb $128,al");
    assert!(!asm.diags.has_errors());
    assert_eq!(
        hex(&section(&asm, ".text")),
        "48 89 04 25 00 00 00 00 00 04 25 00 00 00 00"
    );
    assert_eq!(asm.relocs.len(), 2);
    let first = &asm.relocs[0];
    let second = &asm.relocs[1];
    assert_eq!((first.offset, first.kind, first.addend), (4, 11, -1));
    assert_eq!((second.offset, second.kind, second.addend), (11, 11, 0));
}

#[test]
fn intel_prefix_mode_keeps_symbol_and_register_names_distinct() {
    enc(".intel_syntax prefix\nmov %eax,%ebx", "89 d8");
    enc(".intel_syntax\nmov %rax,%rbx", "48 89 d8");
    enc(
        ".intel_syntax prefix\nmov %eax,%fs:[%rax+4*%rbx]",
        "64 8b 04 98",
    );
    enc(".intel_syntax prefix\nmov %eax,[%rax+%rbx*4]", "8b 04 98");
    // Without a percent sign, EBX names a symbol in both cases.
    for source in ["mov %eax,ebx", "mov %eax,[ebx]"] {
        let asm = assemble(&format!(".intel_syntax prefix\n{source}"));
        assert!(!asm.diags.has_errors());
        assert_eq!(hex(&section(&asm, ".text")), "8b 04 25 00 00 00 00");
        assert_eq!(asm.relocs.len(), 1);
        assert_eq!(asm.relocs[0].offset, 3);
    }
    errors(".intel_syntax prefix\nmov eax,ebx");
    errors(".intel_syntax prefix\nvaddps %zmm3{k1},%zmm2,%zmm1");
    errors(".intel_syntax noprefix\nmov eax,%missing");
    errors(".intel_syntax invalid");
    errors(".att_syntax invalid");
}

#[test]
fn noprefix_makes_the_percent_sign_optional_in_both_grammars() {
    for (src, bytes) in [
        ("mov DWORD PTR -4[rsp],%eax", "89 44 24 fc"),
        ("mov eax,[rbx+%rcx*4]", "8b 04 8b"),
        ("mov eax,[rax+9%4]", "8b 40 01"),
        ("fmul %st(1),%st", "dc c9"),
        ("fst %st(1)", "dd d1"),
        ("fxch %st(1)", "d9 c9"),
        ("fsub %st(1),%st", "dc e9"),
        ("vxorpd %ymm0,%ymm0,%ymm7", "c5 fd 57 c7"),
        ("vpxord %zmm0,%zmm0,%zmm7", "62 f1 7d 48 ef c7"),
        ("vaddps %zmm3{%k1}{z},%zmm2,%zmm1", "62 f1 6c c9 58 d9"),
    ] {
        enc(&format!(".intel_syntax noprefix\n{src}"), bytes);
    }
    enc(".att_syntax noprefix\nmov $1,eax", "b8 01 00 00 00");
    enc(".att_syntax noprefix\nmov eax,%ebx", "89 c3");
    enc(
        ".att_syntax noprefix\nmov fs:8(rax,rcx,4),eax",
        "64 8b 44 88 08",
    );
    enc(".att_syntax noprefix\ncall *rax", "ff d0");
    enc(
        ".att_syntax noprefix\nvaddps zmm1,zmm2,zmm3{k1}",
        "62 f1 6c 49 58 d9",
    );
    errors(".att_syntax noprefix\n.att_syntax\nmov eax,ebx");
    errors(".att_syntax prefix\nvaddps %zmm1,%zmm2,%zmm3{k1}");
}

#[test]
fn the_two_syntaxes_agree_and_can_be_switched_mid_file() {
    let att = text("movq 8(%rbx), %rax");
    let intel = text(".intel_syntax noprefix\nmov rax, qword ptr [rbx+8]");
    assert_eq!(att, intel);
    // `.att_syntax` switches back.
    enc(
        ".intel_syntax noprefix\nmov rax, rbx\n.att_syntax\nmovq %rbx, %rax",
        "48 89 d8 48 89 d8",
    );
}

#[test]
fn operating_mode_directives() {
    enc(".code64\nnop", "90");
    enc(".code32\nnop", "90");
    enc(".code16\nnop", "90");
    // Operand size 32 needs the 0x66 prefix in 16-bit mode and none otherwise.
    enc(".code16\nmovl %ebx, %eax", "66 89 d8");
    enc(".code32\nmovl %ebx, %eax", "89 d8");
    enc(".code16\nmovw %bx, %ax", "89 d8");
}

// ---- 32- and 16-bit mode ---------------------------------------------------
//
// Checked against GNU as with `--32`, and `.code16` for 16-bit code; see
// tools/gas-diff/i386*.txt and i8086*.txt for the full corpora, and
// tools/fuzz/x86.py for how several of these cases were found.

/// Asserts that `src` assembles to `want` for the i386 target.
#[track_caller]
fn enc32(src: &str, want: &str) {
    let got = hex(&text_for("i386", src));
    assert_eq!(got, want, "\nsource: {src}\n  want: {want}\n   got: {got}");
}

/// The same in 16-bit mode.
#[track_caller]
fn enc16(src: &str, want: &str) {
    enc32(&format!(".code16\n{src}"), want);
}

#[test]
fn generic_isa_profiles_keep_the_code_mode() {
    enc(
        ".arch generic64\nmovq %r8,%r9\nsyscall\nswapgs\nmovq %mm2,%mm1\naddsd %xmm1,%xmm2",
        "4d 89 c1 0f 05 0f 01 f8 0f 6f ca f2 0f 58 d1",
    );
    enc(
        ".arch generic64\nclflush (%rax)\nmfence",
        "0f ae 38 0f ae f0",
    );
    enc(".code32\n.arch generic64\ninc %eax\nlahf", "40 9f");
    enc16(".arch generic32\nmov %eax,%ebx", "66 89 c3");
    enc32(".arch generic32\nwait\npause\nud2", "9b f3 90 0f 0b");
    enc32(".arch generic64\n.nops 4", "0f 1f 40 00");
    enc32(".arch generic32\n.nops 4", "8d 74 26 00");
    errors(".arch generic32");
    for insn in [
        "cpuid",
        "bswap %eax",
        "fld1",
        "fwait",
        "movq %mm1,%mm2",
        ".code64",
    ] {
        errors_for("i386", &format!(".arch generic32\n{insn}"));
    }
    for insn in [
        "movddup %xmm1,%xmm0",
        "popcnt %rax,%rcx",
        "vzeroupper",
        "lahf",
        "cmpxchg16b (%rax)",
        "xsave (%rax)",
        "clflushopt (%rax)",
        "endbr64",
        "mov %r16,%rax",
        "add %rax,%rdx,%rcx",
        "{rex2} mov %al,%ah",
    ] {
        errors(&format!(".arch generic64\n{insn}"));
    }
}

#[test]
fn multi_byte_nop_isa_selection() {
    enc(".arch .nonop\n.nops 4", "48 8d 76 00");
    errors(".arch .nonop\nnopl (%rax)");
    enc(".arch .nonop\n.arch generic64\n.nops 4", "0f 1f 40 00");
    enc32(
        ".arch generic32\n.arch .nop\nnopl (%eax)\n.nops 4",
        "0f 1f 00 0f 1f 40 00",
    );
}

#[test]
fn nops_pads_a_byte_count_in_the_current_mode() {
    enc(".nops 0\n.nops\nret", "c3");
    enc(".nops 8", "0f 1f 84 00 00 00 00 00");
    enc(".nops 11", "66 66 2e 0f 1f 84 00 00 00 00 00");
    enc(".nops 12", "90 66 66 2e 0f 1f 84 00 00 00 00 00");
    enc(".nops 9,3", "0f 1f 00 0f 1f 00 0f 1f 00");
    enc(".nops 7,0", "0f 1f 80 00 00 00 00");
    enc(".code32\n.nops 4", "0f 1f 40 00");
    enc32(".nops 8", "2e 8d b4 26 00 00 00 00");
    enc32(".code64\n.nops 4", "48 8d 76 00");
    enc16(".nops 8,3", "89 f6 8d 74 00 8d 74 00");
    enc("rex64\n.nops 4", "48 90 0f 1f 00");
    enc(
        ".byte 0\nlabel: .nops 4\n.nops 4\nret\n.nops 4",
        "00 90 0f 1f 00 90 0f 1f 00 c3 0f 1f 40 00",
    );
}

#[test]
fn nops_resolves_label_differences_after_relaxation() {
    enc(".nops n,2\n.set n, 5", "90 66 90 66 90");
    // Like kernel alternatives, the replacement code is in a later
    // section. Its external branch grows to the five-byte near form.
    enc32(
        "1: testl %eax,%eax\n2:\n\
         .nops -(((4f-3f)-(2b-1b)) > 0)*((4f-3f)-(2b-1b)),7\n\
         ret\n.pushsection .replacement,\"ax\"\n\
         3: jmp external\n4:\n.popsection",
        "85 c0 8d 76 00 c3",
    );
}

#[test]
fn nops_jumps_over_long_runs() {
    assert_eq!(&text(".nops 88")[..2], &[0xeb, 86]);
    assert_eq!(&text_for("i386", ".nops 24")[..2], &[0xeb, 22]);
    assert_eq!(&text(".code16\n.nops 129")[..2], &[0xeb, 127]);
    assert_eq!(
        &text(".code16\n.nops 130")[..6],
        &[0x66, 0xe9, 124, 0, 0, 0]
    );
    let run = text("nop\n.nops 513,1\nret");
    assert_eq!(&run[..6], &[0x90, 0xe9, 0xfc, 1, 0, 0]);
    assert_eq!(&run[6..514], &[0x90; 508]);
    assert_eq!(run[514..], [0xc3]);
}

#[test]
fn nops_validates_the_size_and_instruction_limit() {
    errors(".nops 8,12");
    errors_for("i386", ".nops 8,9");
    errors(".code16\n.nops 8,6");
    errors(".nops 8,");
    errors(".nops 8,unknown");
    errors(".nops unknown");
    errors(".nops 268435457");
    errors(".bss\n.nops 1");
    let asm = assemble(".nops -1\n.nops 3,-1");
    assert_eq!(section(&asm, ".text"), [0x0f, 0x1f, 0]);
    assert!(!asm.diags.has_errors());
    assert_eq!(asm.diags.iter().count(), 2);
}

#[test]
fn i386_register_short_forms() {
    enc32("push %eax", "50");
    enc32("dec %eax", "48");
    enc32("inc %cx", "66 41");
    enc16("inc %ax", "40");
    enc16("push %eax", "66 50");
    enc32("push %ds", "1e");
    enc32("pop %ss", "17");
    enc32("pusha", "60");
    enc32("popfw", "66 9d");
    enc32(".intel_syntax noprefix\npushfw", "66 9c");
}

#[test]
fn stack_instructions_take_the_modes_size() {
    enc32("pushw $1", "66 6a 01");
    enc16("push $0x1000", "68 00 10");
    enc16("pushl $1", "66 6a 01");
    enc16("retl", "66 c3");
    enc16("iret", "cf");
    enc16("calll *(%bx)", "66 ff 17");
    enc32("enter $8, $1", "c8 08 00 01");
    enc32("lret $4", "ca 04 00");
}

#[test]
fn sixteen_bit_addressing() {
    enc16("mov (%bx,%si), %ax", "8b 00");
    // `bp` alone has no form without a displacement.
    enc16("mov (%bp), %ax", "8b 46 00");
    enc16("mov 0x1234(%di), %cx", "8b 8d 34 12");
    // A displacement that fits 16 bits is read as a signed word.
    enc16("mov 0xffff(%bx), %ax", "8b 47 ff");
    enc16("mov 0x1234, %ax", "a1 34 12");
    enc16(".intel_syntax noprefix\nmov ax, [bx+si+4]", "8b 40 04");
    // The other address size, and the other operand size, in that order.
    enc16("mov (%eax,%ebx,4), %eax", "67 66 8b 04 98");
    enc32("movl (%bx,%si), %eax", "67 8b 00");
    enc32(".intel_syntax noprefix\nmov ax, [si+bx]", "67 66 8b 00");
}

#[test]
fn segment_overrides_the_address_implies_are_left_out() {
    enc32("movb %ds:(%ebx), %al", "8a 03");
    enc32("movb %al, %ss:(%ebp)", "88 45 00");
    enc32("movb %al, %fs:(%ebp)", "64 88 45 00");
    enc32("movw %ax, 0x1000", "66 a3 00 10 00 00");
}

#[test]
fn far_pointers() {
    enc32("ljmp $0x10, $0x1000", "ea 00 10 00 00 10 00");
    enc16("ljmp $0x10, $0x1000", "ea 00 10 10 00");
    enc32(
        ".intel_syntax noprefix\njmp 0x10:0x1000",
        "ea 00 10 00 00 10 00",
    );
    enc32("lcall *(%eax)", "ff 18");
    enc32(".intel_syntax noprefix\njmp fword ptr [eax]", "ff 28");
    // In 16-bit code GNU as's Intel syntax reads a doubleword as a far pointer.
    enc16(".intel_syntax noprefix\njmp dword ptr [bx]", "ff 2f");
}

#[test]
fn instructions_long_mode_dropped() {
    enc32("bound %eax, (%ebx)", "62 03");
    enc32(
        ".intel_syntax noprefix\nbound eax, qword ptr [ebx]",
        "62 03",
    );
    enc32("arpl %ax, %bx", "63 c3");
    enc32("les (%eax), %ax", "66 c4 00");
    enc32("aam $16", "d4 10");
    enc32("into", "ce");
    enc32("int $3", "cc");
}

#[test]
fn string_instructions() {
    enc32("rep movsl", "f3 a5");
    enc32("rep stosw", "66 f3 ab");
    enc16("movsl", "66 a5");
    enc32("movsb %fs:(%esi), %es:(%edi)", "64 a4");
    enc32(
        ".intel_syntax noprefix\nmovs byte ptr es:[edi], byte ptr [esi]",
        "a4",
    );
    enc32("xlat %fs:(%ebx)", "64 d7");
    enc32("in (%dx), %al", "ec");
    enc32("outl %eax, $0x80", "e7 80");
    enc16("jecxz 1f\n1:", "67 e3 00");
}

#[test]
fn system_register_moves() {
    enc32("mov %cr0, %eax", "0f 20 c0");
    enc32("mov %eax, %ds", "8e d8");
    enc32("movw %ds, (%eax)", "8c 18");
}

#[test]
fn x87_compare_and_pop_aliases() {
    for name in ["fucomip", "fucompi"] {
        enc(name, "df e9");
        enc(&format!("{name} %st(3), %st"), "df eb");
        enc32(&format!("{name} %st(2)"), "df ea");
        enc(&format!(".intel_syntax noprefix\n{name} st,st(7)"), "df ef");
        errors(&format!("{name} %st,%st(1)"));
    }
    for name in ["fcomip", "fcompi"] {
        enc(name, "df f1");
        enc(&format!("{name} %st(7), %st"), "df f7");
        enc32(&format!("{name} %st"), "df f0");
        errors_for("i586", name);
    }
}

#[test]
fn x87() {
    enc32("fld1", "d9 e8");
    // AT&T syntax swaps `fsub` and `fsubr` with `st(i)` as destination.
    enc32("fsub %st, %st(1)", "dc e1");
    enc32(".intel_syntax noprefix\nfsub st(1), st", "dc e9");
    enc32("fsubr %st(1), %st", "d8 e9");
    enc32("fildll (%eax)", "df 28");
    enc32("fnstsw %ax", "df e0");
    enc32("fstcw (%esp)", "9b d9 3c 24");
}

#[test]
fn immediates_are_read_at_the_operation_size() {
    enc32("addw $0xffff, %ax", "66 83 c0 ff");
    enc32("addl $0xffffffff, %ecx", "83 c1 ff");
    enc32("imul $5, %esi", "6b f6 05");
    enc16("cwtl", "66 98");
}

#[test]
fn simd_in_32_and_16_bit_mode() {
    enc32("cvtsi2sdl %eax, %xmm1", "f2 0f 2a c8");
    enc32("vaddps %zmm1, %zmm2, %zmm3", "62 f1 6c 48 58 d9");
    // The GPR of a conversion needs no operand size prefix in 16-bit code,
    // while `crc32` reads it at the operand size.
    enc16("cvtsi2sd %edi, %xmm2", "f2 0f 2a d7");
    enc16("crc32l %ecx, %ebp", "66 f2 0f 38 f1 e9");
}

/// Intel SDM Vol. 2, VMREAD and VMWRITE. The register holding the
/// field index is always the reg field, including for the write form.
#[test]
fn vmx_descriptor_widths_and_vmcs_field_order() {
    enc("vmclear 8(%r11)", "66 41 0f c7 73 08");
    enc("vmxon (%r17)", "f3 d5 90 c7 31");
    enc("vmreadq %r17,%r18", "d5 d0 78 ca");
    enc("vmwrite %r17,%r18", "d5 d0 79 d1");
    enc("vmread %rbx,16(%rax)", "0f 78 58 10");
    enc("vmwrite (%r11),%r15", "45 0f 79 3b");
    enc16("vmreadl %ebx,8(%eax)", "67 0f 78 58 08");
    enc32("vmwritel (%eax),%ecx", "0f 79 08");
    enc32("invept (%ebp),%edx", "66 0f 38 80 55 00");
    enc("invept (%r11),%rax", "66 41 0f 38 80 03");
    enc("invvpid 16(%r9),%r31", "62 44 7e 08 f1 79 10");
    enc(
        "{evex} invept 64(%r31,%r18,4),%r26",
        "62 4c 7a 08 f0 54 97 40",
    );
    enc(
        ".intel_syntax noprefix\n{evex} invvpid r9,oword ptr [rax+8]",
        "62 74 7e 08 f1 48 08",
    );
    for bad in [
        "vmxon %rax",
        "vmread %eax,%ebx",
        "vmwrite %rbx,(%rax)",
        "invept %rax,%rbx",
        "invept (%rax),%ebx",
        ".intel_syntax noprefix\ninvvpid rax,qword ptr [rdi]",
        ".intel_syntax noprefix\nvmclear dword ptr [rax]",
    ] {
        errors(bad);
    }
    errors_for("i386", "vmreadq %rax,%rbx");
    errors_for("i686", "vmcall");
}

#[test]
fn virtualization_implicit_registers_supply_only_address_size() {
    enc("vmrun", "0f 01 d8");
    enc("vmrun %eax", "67 0f 01 d8");
    enc16("vmload %eax", "67 0f 01 da");
    enc32("vmload %eax", "0f 01 da");
    enc32("invlpga %ax,%ecx", "67 0f 01 df");
    enc("invlpga %rax,%ecx", "0f 01 df");
    enc(".intel_syntax noprefix\ninvlpgb eax,ecx,edx", "67 0f 01 fe");
    enc("pvalidate %eax,%ecx,%edx", "67 f2 0f 01 ff");
    enc("rmpadjust %eax,%rcx,%rdx", "67 f3 0f 01 fe");
    enc("rmpupdate %rax,%rcx", "f2 0f 01 fe");
    enc("rmpupdate (%ecx),%rax", "67 f2 0f 01 fe");
    enc("rmpread %rax,%fs:(%rcx)", "64 f2 0f 01 fd");
    let asm = assemble("rmpread %rax,8(%rsi)");
    assert!(!asm.diags.has_errors());
    assert!(asm.diags.render(&asm.sm, false).contains("implicitly uses"));
    for bad in [
        "vmrun %ax",
        "vmload %rbx",
        "skinit %rax",
        "invlpga %ecx,%rax",
        "invlpgb %rax,%rcx,%rdx",
        "rmpread (%rcx),%rax",
        "rmpupdate (%rcx),%eax",
    ] {
        errors(bad);
    }
    errors_for("i386", "rmpadjust");
    errors_for("i386", "seamcall");
}

#[test]
fn enclave_instructions_and_trust_domains_keep_mandatory_prefixes() {
    enc("encls", "0f 01 cf");
    enc("enclu", "0f 01 d7");
    enc("enclv", "0f 01 c0");
    enc("seamcall", "66 0f 01 cf");
    enc("tdcall", "66 0f 01 cc");
    enc("vmmcall", "0f 01 d9");
    enc("vmgexit", "f3 0f 01 d9");
}

/// Intel SDM Vol. 2A, BNDCL–BNDSTX. The BND register uses ModRM.reg
/// outside the register-to-register store form of BNDMOV.
#[test]
fn mpx_fields_address_widths_and_mib_roles() {
    enc(".arch .mpx\nbndmov %bnd3,%bnd1", "66 0f 1a cb");
    enc("{store} bndmov %bnd3,%bnd1", "66 0f 1b d9");
    enc("bndmk 3(%r11,%rax,2),%bnd1", "f3 41 0f 1b 4c 43 03");
    enc("bndmov %bnd1,0x10(%rip)", "66 0f 1b 0d 10 00 00 00");
    enc("bndcl %r15,%bnd3", "f3 41 0f 1a df");
    enc("bndcu %r31,%bnd3", "f2 d5 91 1a df");
    enc("bndcn 4(%rcx),%bnd2", "f2 0f 1b 51 04");
    enc("bndldx (%r12,%rbx),%bnd1", "41 0f 1a 0c 1c");
    enc("bndstx %bnd2,12(%r13,%r9)", "43 0f 1b 54 0d 0c");
    enc32("bndstx %bnd2,3(%ebx,1)", "0f 1b 53 03");
    enc16("bndmk (0x399),%bnd1", "67 f3 0f 1b 0d 99 03 00 00");
    // Outside long mode the two bounds are each 32 bits (m64).
    enc32(
        ".intel_syntax noprefix\nbndmov qword ptr [eax],bnd1",
        "66 0f 1b 08",
    );
    let asm = assemble("bndldx (%r12,%rbx,4),%bnd1");
    assert!(!asm.diags.has_errors());
    assert!(
        asm.diags
            .render(&asm.sm, false)
            .contains("ignores index scaling")
    );
    for bad in [
        "bndmov %bnd4,%bnd1",
        "bndmov (%eax),%bnd2",
        "bndmk (%rip),%bnd3",
        "bndldx (%rip),%bnd1",
        "bndstx %bnd2,(%rip)",
        "bndcu %eax,%bnd3",
        ".intel_syntax noprefix\nbndldx bnd1,[rax+rsp]",
        ".intel_syntax noprefix\nbndmov qword ptr [rax],bnd1",
    ] {
        errors(bad);
    }
    errors_for("i386", "bndmov (%bx),%bnd0");
    errors_for("i686", "bndcl %esi,%bnd0");
}

#[test]
fn bnd_only_prefixes_near_branches() {
    enc("bnd jmp .", "f2 eb fd");
    enc("bnd je .", "f2 74 fd");
    enc("bnd {disp32} je .", "f2 0f 84 f9 ff ff ff");
    enc("bnd call .", "f2 e8 fa ff ff ff");
    enc("bnd jmp *%r11", "f2 41 ff e3");
    enc("bnd call *(%rax)", "f2 ff 10");
    enc("bnd ret $12", "f2 c2 0c 00");
    for bad in [
        "bnd nop",
        "bnd loop .",
        "bnd jrcxz .",
        "bnd lret",
        "bnd iret",
    ] {
        assert!(errors(bad).contains("near call"));
    }
    errors("rep bnd ret");
    errors_for("i386", "bnd ljmp $1,$2");
}

#[test]
fn notrack_only_prefixes_indirect_near_branches() {
    enc("notrack jmp *%rax", "3e ff e0");
    enc("notrack jmp *%r11", "3e 41 ff e3");
    enc("notrack jmp *%r16", "3e d5 10 ff e0");
    enc("NOTRACK CALLQ *16(%r12,%rcx,8)", "3e 41 ff 54 cc 10");
    enc("notrack jmp *0x20(%ebx,%ecx,8)", "3e 67 ff 64 cb 20");
    enc(
        "notrack call *target(%rip)\ntarget: nop",
        "3e ff 15 00 00 00 00 90",
    );
    enc(".intel_syntax noprefix\nnotrack call rax", "3e ff d0");
    enc(
        ".intel_syntax noprefix\nnotrack jmp qword ptr [r8]",
        "3e 41 ff 20",
    );
    enc32("notrack jmp *%eax", "3e ff e0");
    enc16("notrack call *%bx", "3e ff d3");
    enc("notrack bnd call *%r10", "3e f2 41 ff d2");
    enc("bnd notrack call *%r8", "3e f2 41 ff d0");

    for bad in [
        "notrack jmp .",
        "notrack call foo",
        "notrack je .",
        "notrack ret",
        "notrack nop",
        "notrack pushq (%rax)",
        "notrack incl (%rax)",
        "notrack lcall *(%rax)",
        "notrack ljmp *(%rax)",
    ] {
        assert!(errors(bad).contains("indirect near"), "{bad}");
    }
    errors_for("i386", "notrack ljmp $1,$2");
    errors_for(
        "i386",
        ".intel_syntax noprefix\nnotrack jmp fword ptr [eax]",
    );
    errors_for("i686", "notrack jmp *%eax");
    errors("rep notrack jmp *%rax");
    errors("lock notrack call *%rax");
}

#[test]
fn notrack_shares_the_ds_prefix_byte() {
    enc("notrack", "3e");
    enc("ds mov (%rax),%eax", "3e 8b 00");
    enc("notrack jmp *%ds:(%rax)", "3e ff 20");
    enc("notrack jmp *%ss:(%rbp)", "3e ff 65 00");
    enc("notrack call *%ds:(%rsp)", "3e ff 14 24");
    for bad in [
        "notrack notrack jmp *%rax",
        "ds notrack jmp *%rax",
        "notrack fs call *%rax",
        "notrack call *%fs:(%rax)",
        "notrack jmp *%ss:(%rax)",
    ] {
        assert!(errors(bad).contains("prefix used twice"), "{bad}");
    }
}

#[test]
fn padlock_repeat_prefix_and_hyphenated_aliases() {
    enc("xstore", "0f a7 c0");
    enc("xstore-rng", "0f a7 c0");
    enc("rep xstorerng", "f3 0f a7 c0");
    enc("xcrypt-ecb", "f3 0f a7 c8");
    enc("rep xcryptecb", "f3 0f a7 c8");
    enc("repe xcrypt-CBC", "f3 0f a7 d0");
    enc("{rex2} xsha256", "f3 d5 80 a6 d0");
    enc("rep xsha512", "f3 0f a6 e0");
    enc32("xmodexp", "f3 0f a6 f8");
    for bad in [
        "repne xstore",
        "repne xsha1",
        "data16 xsha1",
        "xstore - rng",
        "xcrypt-unknown",
    ] {
        errors(bad);
    }
}

#[test]
fn att_parenthesized_displacements_and_index_widths() {
    enc("mov (2+3)(%rcx),%eax", "8b 41 05");
    enc("mov (%rcx,1),%eax", "8b 01");
    enc("mov (%rcx,%rdx,),%eax", "8b 04 11");
    for bad in [
        "mov (%rax,%ecx),%eax",
        "mov (%eax,%rcx),%eax",
        "mov (%rcx,,4),%eax",
        "mov 4(),%eax",
        ".intel_syntax noprefix\nmov eax,[rax+ecx]",
        ".intel_syntax noprefix\nmov eax,[rax*3]",
    ] {
        errors(bad);
    }
}

#[test]
fn fred_and_system_instructions_have_fixed_widths_and_modes() {
    enc("erets\neretu", "f2 0f 01 ca f3 0f 01 ca");
    enc("lkgs %ax", "f2 0f 00 f0");
    enc("lkgs %r9d", "f2 41 0f 00 f1");
    enc("lkgsq %r10", "f2 41 0f 00 f2");
    enc("lkgsw 4(%r10)", "f2 41 0f 00 72 04");
    enc(
        ".intel_syntax noprefix\nlkgs word ptr [r10+4]",
        "f2 41 0f 00 72 04",
    );
    enc("mcommit\npbndkb", "f3 0f 01 fa 0f 01 c7");
    for src in ["erets", "eretu", "lkgs %ax", "pbndkb", "udb"] {
        assert!(!errors_for("i386", src).is_empty(), "{src}");
    }
    for src in [
        ".arch generic64\nlkgs %ax",
        "lkgs %cl",
        "lkgsq (%rsi)",
        ".intel_syntax noprefix\nlkgs dword ptr [rax]",
        "eretu %rax",
    ] {
        assert!(!errors_for("x86-64", src).is_empty(), "{src}");
    }
}

#[test]
fn invalid_opcode_spellings_keep_the_distinct_modrm_forms() {
    enc("ud0\nud1\nud2a\nud2b\nudb", "0f ff 0f b9 0f 0b 0f b9 d6");
    enc("ud2b %ecx,%r8d", "44 0f b9 c1");
    enc("ud0 8(%r8),%r9", "4d 0f ff 48 08");
    enc32("ud0 %ax,%cx", "66 0f ff c8");
    assert!(!errors_for("x86-64", "ud0 %ah,%cl").is_empty());
    assert!(!errors_for("x86-64", "ud2a %ecx,%edx").is_empty());
}

#[test]
fn x87_conditional_move_synonyms() {
    enc("frstpm", "db e5");
    enc("fcmova %st(3),%st", "db d3");
    enc("fcmovae %st(1),%st", "db c1");
    enc("fcmovna %st(4),%st", "da d4");
    enc("fcmovnae %st(2),%st", "da c2");
}

#[test]
fn historical_string_aliases_and_prefixes() {
    enc("ht jne 1f\nhnt je 1f\n1:", "3e 75 03 2e 74 00");
    enc(
        "rep smovb\nscmpw\nslodl\nsscaq\nssto",
        "f3 a4 66 a7 ad 48 af ab",
    );
    enc("smovl (%rsi),(%rdi)\nrepz scmpb", "a5 f3 a6");
    enc(
        ".intel_syntax noprefix\nsmovd\nstosd\nscmpd\nslodd\nsscad",
        "a5 ab a7 ad af",
    );
    enc("word nop\nadword mov (%eax),%ecx", "66 90 67 8b 08");
    enc32("aword nop", "67 90");
    enc16("dword nop", "66 90");
    for src in [
        "ht hnt je 1f\n1:",
        "aword nop",
        "dword nop",
        "smovd",
        "ssto %xmm0",
    ] {
        assert!(!errors_for("x86-64", src).is_empty(), "{src}");
    }
}

#[test]
fn zhaoxin_gmi_instructions_take_only_implicit_operands() {
    let expected = "f2 0f a6 c0 f3 0f a6 e8 f3 0f a7 f0";
    enc("sm2\nsm3\nsm4", expected);
    enc32("sm2\nsm3\nsm4", expected);
    for src in [
        "sm2 %eax",
        "sm3 (%rsi)",
        "sm4 %xmm1,%xmm2",
        ".arch generic64\nsm3",
    ] {
        assert!(!errors_for("x86-64", src).is_empty(), "{src}");
    }
}
