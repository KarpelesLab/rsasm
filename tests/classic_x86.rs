//! AT&T-mode instruction encodings checked against x86_64-elf-as 2.47.
#![cfg(feature = "x86")]

mod common;
use common::*;
use rsasm::arch::{self, CpuOption};

#[test]
fn att_widths_and_segmented_addressing() {
    assert_eq!(
        hex(&text_for(
            "ia32",
            "movb %al,%bh\nmovw %bx,%ax\nmovl 8(%ebx,%ecx,4),%eax"
        )),
        "88 c7 66 89 d8 8b 44 8b 08"
    );
    assert_eq!(
        hex(&text_for("8086", "movw 4(%bx,%si),%dx\nrep movsw\nwait")),
        "8b 50 04 f3 a5 9b"
    );
    assert_eq!(
        hex(&text_for(
            "80186",
            "enter $32,$0\nleave\npushw $4\npopw %ax"
        )),
        "c8 20 00 00 c9 6a 04 58"
    );
    assert_eq!(
        hex(&text_for("80286", "clts\narpl %ax,%bx\nlsl %cx,%dx")),
        "0f 06 63 c3 0f 03 d1"
    );
    assert_eq!(hex(&text_for("8086", "shlw $1,%ax")), "d1 e0");
    assert_eq!(
        hex(&text_for("80386", "nop\n.p2align 3")),
        "90 90 90 90 90 90 90 90"
    );
}

#[test]
fn restrict_isa_by_matched_form() {
    for (old, new, src) in [
        ("8086", "80186", "enter $1,$0"),
        ("8086", "80186", "shlw $2,%ax"),
        ("8086", "80186", "pushw $4"),
        ("80186", "80286", "arpl %ax,%bx"),
        ("80186", "80286", "clts"),
        ("80286", "80386", "movl %eax,%ebx"),
        ("80286", "80386", "movw %fs,%ax"),
        ("80286", "80386", "movw (%eax),%ax"),
        ("80286", "80386", "fsin"),
        ("80386", "80486", "bswap %eax"),
        ("80386", "80486", "invlpg (%eax)"),
        ("80486", "i586", "rdtsc"),
        ("i586", "i686", "cmovz %bx,%ax"),
        ("i586", "i686", "fcmovb %st(1),%st"),
    ] {
        errors_for(old, src);
        assert!(!text_for(new, src).is_empty(), "{new} {src}");
    }
    for src in [
        "paddb %mm0,%mm1",
        "vaddps %xmm0,%xmm1,%xmm2",
        "xbegin .",
        "xabort $5",
        "fisttpl (%ecx)",
        ".code64\nmovq %rax,%rbx",
    ] {
        errors_for("i686", src);
    }
    errors_for("8086", ".code32\nnop");
    errors_for("8086", "movw %fs:4(%bx),%ax");
}

#[test]
fn test_register_moves() {
    for target in ["80386", "80486", "ia32"] {
        assert_eq!(
            hex(&text_for(
                target,
                "movl %tr6,%eax\nmov %tr7,%ecx\nmovl %ebx,%tr6"
            )),
            "0f 24 f0 0f 24 f9 0f 26 f3"
        );
        assert_eq!(
            hex(&text_for(target, ".code16\nmovl %tr6,%edx")),
            "0f 24 f2"
        );
    }
    for target in ["i586", "x86-64", "80286"] {
        errors_for(target, "movl %tr6,%eax");
    }
    for n in 0..8 {
        let read = format!("movl %tr{n},%eax");
        let write = format!("movl %eax,%tr{n}");
        for (target, first) in [("80386", 6), ("80486", 3)] {
            if n < first {
                errors_for(target, &read);
                errors_for(target, &write);
            } else {
                let modrm = 0xc0 | (n << 3);
                assert_eq!(text_for(target, &read), [0x0f, 0x24, modrm]);
                assert_eq!(text_for(target, &write), [0x0f, 0x26, modrm]);
            }
        }
    }
    errors_for("80386", "movw %tr6,%ax");
    errors_for("80486", "movl %tr8,%eax");
}

#[test]
fn pre_386_conditional_branches_relax_to_inverse_and_jump() {
    let src = "je 1f\n.space 142\n1:";
    assert_eq!(hex(&text_for("8086", src)[..5]), "75 03 e9 8e 00");
    assert_eq!(
        hex(&text_for("80386", &format!(".code16\n{src}"))[..4]),
        "0f 84 8e 00"
    );
    let backward = text_for("80286", "1: .space 142\nja 1b");
    assert_eq!(hex(&backward[142..]), "76 03 e9 6d ff");
    assert_eq!(hex(&text_for("8086", "je 1f\nnop\n1:")), "74 01 90");
    let asm = assemble_for("80186", "je external");
    assert_eq!(asm.relocs.len(), 1);
    let r = &asm.relocs[0];
    assert_eq!((r.offset, r.kind), (3, 21)); // R_386_PC16
    assert_eq!(hex(&text_for("80186", "je external")), "75 03 e9 fe ff");
}

#[test]
fn legacy_modes_and_cpu_options() {
    // The original targets select a code mode without limiting the ISA.
    assert_eq!(hex(&text_for("i8086", "movl %eax,%ebx")), "66 89 c3");
    assert_eq!(hex(&text_for("i386", "bswap %eax")), "0f c8");
    errors_for("i386", ".cpu i8086\nmovl %eax,%ebx");
    errors_for("i386", ".cpu i386\nbswap %eax");
    assert_eq!(hex(&text_for("i386", ".cpu i8086\nmovw %bx,%ax")), "89 d8");
    let target = arch::lookup("i386").unwrap();
    let mut st = target.initial_state();
    for opt in [CpuOption::Arch, CpuOption::Cpu] {
        target.select_option(&mut st, opt, "i286").unwrap();
        assert_eq!(st.bits, 16);
        assert!(target.select_option(&mut st, opt, "nonexistent").is_err());
    }
}
