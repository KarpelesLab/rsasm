//! ARM and Thumb literal pools, mapping symbols, `adr`, interworking and
//! `it` blocks. The whole-object comparisons in `tools/xas-diff` use GNU
//! as 2.47. Where it differs from AAELF32 we check the ABI directly.

#![cfg(feature = "arm")]

mod common;
use common::*;
use rsasm::assembler::{Assembler, ImplicitIt, Options};

/// The mapping symbols of an assembled source, as `(section, offset, name)`.
fn mapping(arch: &str, src: &str) -> Vec<(String, u64, &'static str)> {
    let asm = assemble_for(arch, src);
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    asm.mapping_symbols
        .iter()
        .map(|m| {
            let name = asm.interner.get(asm.section(m.section).name).to_string();
            (name, m.offset, m.name)
        })
        .collect()
}

fn text(entries: &[(u64, &'static str)]) -> Vec<(String, u64, &'static str)> {
    entries
        .iter()
        .map(|&(o, n)| (".text".to_string(), o, n))
        .collect()
}

// ---- literal pools -----------------------------------------------------------

/// A pool collects the literals since the last `.ltorg`; equal numbers share
/// an entry, a number a `mov` or `mvn` can hold is moved instead, and a pool
/// still open at the end of the section is written there.
#[test]
fn arm_literal_pools() {
    let src = "f:      ldr     r0, =0x12345678
        mov     r0, r1
        .ltorg
        ldr     r0, =0x12345678
        ldreq   r1, =0x87654321
        ldrne   r2, =0x100
        ldr     r3, =f
        bx      lr
";
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 00 1f e5 01 00 a0 e1 78 56 34 12 0c 00 9f e5 0c 10 9f 05 01 2c a0 13 \
         08 30 9f e5 1e ff 2f e1 78 56 34 12 21 43 65 87 00 00 00 00"
    );
    assert_eq!(
        mapping("arm", src),
        text(&[(0, "$a"), (8, "$d"), (0xc, "$a"), (0x20, "$d")])
    );
    // The entry for a label is relocated against its section.
    let asm = assemble_for("arm", src);
    assert_eq!(asm.relocs.len(), 1);
    assert_eq!((asm.relocs[0].offset, asm.relocs[0].kind), (0x28, 2));
}

/// Thumb moves a number with a 32-bit `mov.w`, `mvn.w` or `movw`, never a
/// flag-setting 16-bit `movs`, and aligns its pool with zeros, marking the
/// padding as data as well as the pool.
#[test]
fn thumb_literal_pools() {
    let src = "f:      ldr     r0, =0x12345678
        movs    r0, r0
        bx      lr
        .ltorg
        ldr     r1, =0xff
        ldr     r2, =0xffffff00
        ldr     r3, =0x1234
        ldr     r4, =0x12345678
        ldr.w   r5, =0x12345678
";
    assert_eq!(
        hex(&text_for("thumb", src)),
        "01 48 00 00 70 47 00 00 78 56 34 12 4f f0 ff 01 6f f0 ff 02 41 f2 34 23 \
         01 4c df f8 04 50 00 00 78 56 34 12"
    );
    assert_eq!(
        mapping("thumb", src),
        text(&[
            (0, "$t"),
            (6, "$d"),
            (8, "$d"),
            (0xc, "$t"),
            (0x1e, "$d"),
            (0x20, "$d")
        ])
    );
}

/// A 16-bit load reaches 1020 bytes forward; past that, or when the code
/// before the pool grows, layout takes the 32-bit form.
#[test]
fn thumb_literal_loads_grow_out_of_reach() {
    let near = text_for("thumb", "ldr r0, =0x12345678\n.space 1018\n.ltorg\n");
    assert_eq!(hex(&near[..2]), "fe 48");
    let nearest = text_for("thumb", "ldr r0, =0x12345678\n.space 1022\n.ltorg\n");
    assert_eq!(hex(&nearest[..2]), "ff 48");
    let far = text_for("thumb", "ldr r0, =0x12345678\n.space 1024\n.ltorg\n");
    assert_eq!(hex(&far[..4]), "df f8 00 04");
    let grown = text_for(
        "thumb",
        "ldr r0, =0x12345678\nldr r1, =0x12345679\n.space 1014\nb far\n.ltorg\n\
         .space 2048\nfar: bx lr\n",
    );
    assert_eq!(hex(&grown[..6]), "ff 48 df f8 00 14");
}

/// Sizes are picked walking the section, each against the growth so far, as
/// GNU as's ARM relaxation picks them: once the first `adr` has grown, the
/// label the second one needs is on a word boundary again, so it stays 16
/// bits. (llvm-mc, deciding from where things were, widens both.)
#[test]
fn thumb_relaxation_follows_the_growth_so_far() {
    assert_eq!(
        hex(&text_for(
            "thumb",
            "adr r3, l2\nadr r0, l0\nb l5\nldr r12, =l1\nl0: bx lr\nl1: nop\nl2: nop\n\
             l3: nop\nl4: bx lr\nl5: bx lr\n"
        )),
        "0f f2 0c 03 01 a0 06 e0 df f8 0c c0 70 47 00 bf 00 bf 00 bf 70 47 70 47 \
         0e 00 00 00"
    );
}

#[test]
fn a_pool_out_of_reach_is_refused() {
    let e = errors_for("arm", "ldr r0, =0x12345678\n.space 4096\nbx lr\n");
    assert!(e.contains("-4095 to 4095"), "{e}");
    assert!(e.contains("put an `.ltorg` nearer"), "{e}");
    let e = errors_for("thumb", "ldr.n r0, =0x12345678\n.space 1026\n.ltorg\n");
    assert!(e.contains("0 to 1020"), "{e}");
    // The halfword loads address in mode 3, whose offset is eight bits.
    let e = errors_for("arm", "ldrh r0, =0x12345678\n.space 300\n.pool\n");
    assert!(e.contains("-255 to 255"), "{e}");
    assert!(e.contains("put an `.ltorg` nearer"), "{e}");
    assert!(
        errors_for("arm", "strb r0, =1")
            .contains("a store has nothing to load from a literal pool")
    );
    assert!(errors_for("arm", "ldr r0, =0x100000000").contains("32-bit word"));
}

// ---- adr and adrl ----------------------------------------------------------------

/// ARM `adr` is an `add` or `sub` from the PC; `adrl` adds a second one, or a
/// no-op where one reaches.
#[test]
fn arm_adr_and_adrl() {
    assert_eq!(
        hex(&text_for(
            "arm",
            "back: nop\nadr r0, back\nadr r1, fwd\nadreq r2, fwd\nadr lr, back + 4\nfwd: bx lr\n"
        )),
        "00 f0 20 e3 0c 00 4f e2 04 10 8f e2 00 20 8f 02 14 e0 4f e2 1e ff 2f e1"
    );
    let far = text_for(
        "arm",
        "back: adrl r0, near\nadrl r1, far\nadrl r2, back\nnear: nop\n.space 0x10000\n\
         far: adrl r3, back\nadrlne r4, near\nbx lr\n",
    );
    assert_eq!(
        hex(&far[..24]),
        "10 00 8f e2 00 00 a0 e1 0c 10 8f e2 01 18 81 e2 18 20 4f e2 00 00 a0 e1"
    );
    assert_eq!(
        hex(&far[0x1001c..0x1002c]),
        "24 30 4f e2 01 38 43 e2 14 40 4f 12 01 48 44 12"
    );
    let e = errors_for("arm", "adr r0, far\n.space 1014\nfar: bx lr\n");
    assert!(e.contains("try `adrl`"), "{e}");
}

/// Thumb `adr` is 16 bits for a low register and a word-aligned label up to
/// 1020 bytes ahead, and `addw`/`subw` from the PC otherwise.
#[test]
fn thumb_adr() {
    assert_eq!(
        hex(&text_for(
            "thumb",
            "back: nop\nadr r0, back\nadr r1, fwd\nadr r8, fwd\nadr.w r2, fwd\n\
             adr r3, odd\n.p2align 2, 0\nfwd: bx lr\nodd: bx lr\n"
        )),
        "00 bf af f2 04 00 03 a1 0f f2 08 08 0f f2 04 02 0f f2 02 03 70 47 70 47"
    );
}

#[test]
fn inst_emits_code_in_manual_word_order_and_consumes_predicate_slots() {
    let src = ".inst 0xe1a00000\n.word 1\n.thumb\n.inst 0xbf00, 0xf0008000\n.inst.w 0x1234\n.inst.n 0xe800";
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 00 a0 e1 01 00 00 00 00 bf 00 f0 00 80 00 00 34 12 00 e8"
    );
    assert_eq!(
        mapping("arm", src),
        text(&[(0, "$a"), (4, "$d"), (8, "$t")])
    );
    assert_eq!(
        hex(&text_for(
            "thumb",
            "ite eq\n.inst.n 0xbf00\nmovne r0,r1\nnop"
        )),
        "0c bf 00 bf 08 46 00 bf"
    );
    assert_eq!(
        hex(&text_for(
            "thumb",
            ".cpu cortex-m55\nvpste\n.inst.w 0xef020844\nvsube.i8 q0,q1,q2"
        )),
        "71 fe 4d 8f 02 ef 44 08 02 ff 44 08"
    );
    assert_eq!(
        hex(&text_for("thumb", ".inst 0xe7ff,0xe8000000,-1")),
        "ff e7 00 e8 00 00 ff ff ff ff"
    );
    for src in [
        ".inst.n 0x10000",
        ".inst.n -1",
        ".inst 0xe800",
        ".inst 0x12345678",
        ".inst symbol",
        ".inst.w 1,",
    ] {
        errors_for("thumb", src);
    }
    errors_for("arm", ".inst.n 1");
    errors_for("arm", ".inst.w 0xf0000000");
}

// ---- mapping symbols -----------------------------------------------------------

/// Every change between code and data is marked, alignment padding with no-ops
/// is code, and an odd remainder of it is data.
#[test]
fn mapping_symbols_mark_code_and_data() {
    let src = "f:      mov     r0, r1
        .word   1, 2
        .byte   3
        .p2align 2
        mov     r1, r2
        .ascii  \"ab\"
        .balign 4, 0xaa
        bx      lr
";
    assert_eq!(
        hex(&text_for("arm", src)),
        "01 00 a0 e1 01 00 00 00 02 00 00 00 03 00 00 00 02 10 a0 e1 61 62 aa aa \
         1e ff 2f e1"
    );
    assert_eq!(
        mapping("arm", src),
        text(&[
            (0, "$a"),
            (4, "$d"),
            (0xd, "$d"),
            (0x10, "$a"),
            (0x14, "$d"),
            (0x18, "$a")
        ])
    );
}

/// Data before any code is marked from the start of the section once code
/// follows, but not in a section that never has code.
#[test]
fn data_before_code_is_marked_from_the_start() {
    assert_eq!(
        mapping("arm", ".byte 1\n.p2align 1\nmov r0, r0\n.data\n.word 1\n"),
        text(&[(0, "$d"), (1, "$d"), (2, "$a")])
    );
}

/// AAELF32, "Mapping symbols", requires a marker at the beginning of
/// every mixed section. GNU as 2.47 starts its first `$d` at the `.space`,
/// leaving the initial word uncovered. The differential range tests use
/// a single `.space` for the same zero bytes. Check the split form here.
#[test]
fn backward_loads_mark_the_initial_word_in_the_elf_symbol_table() {
    // The PC base is the instruction address plus 8 for A32, plus 4
    // and rounded down to a word for Thumb. LDR subtracts 0xffc bytes
    // and LDC subtracts 0xff words to reach offset zero.
    for (arch, space, instruction, code, encoding) in [
        ("arm", 4080, "ldr r0, back", "$a", [0xfc, 0x0f, 0x1f, 0xe5]),
        (
            "arm",
            1008,
            "ldc p1, c2, back",
            "$a",
            [0xff, 0x21, 0x1f, 0xed],
        ),
        (
            "thumb",
            1012,
            "ldc p1, c2, back",
            "$t",
            [0x1f, 0xed, 0xff, 0x21],
        ),
    ] {
        let src = format!(".syntax unified\nback: .word 0\n.space {space}\n{instruction}\n");
        let asm = assemble_for(arch, &src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        let at = space + 4;
        assert_eq!(
            &section(&asm, ".text")[at..],
            &encoding,
            "{arch} {instruction}"
        );
        let syms = symbols(&asm);
        // st_info == 0 means STB_LOCAL and STT_NOTYPE.
        assert!(syms.contains(&("$d".into(), 0, 0)), "{syms:?}");
        assert!(syms.contains(&(code.into(), at as u32, 0)), "{syms:?}");
    }
}

/// The no-ops padding a section's tail are the instruction set recorded on
/// the fragment they land in. An instruction stamps its own set on the
/// fragment it is written into, so a `.arm` after the section was left
/// changes nothing; but a relaxable Thumb load is a fragment of its own in
/// GNU as, and the padding after it takes the set in force when the file
/// ends, whose no-op may not fit — two bytes of ARM padding are zeros, with
/// a `$d` over them.
#[test]
fn a_section_tail_is_padded_for_its_last_fragment() {
    let kept = ".text\nbx lr\n.code 16\nbx lr\n.data\n.arm\n";
    assert_eq!(hex(&text_for("arm", kept)), "1e ff 2f e1 70 47 00 bf");
    assert_eq!(mapping("arm", kept)[..2], text(&[(0, "$a"), (4, "$t")])[..]);
    let relaxed = ".text\nbx lr\n.code 16\nstr r0, [r3, #4]\n.data\n.arm\n";
    assert_eq!(hex(&text_for("arm", relaxed)), "1e ff 2f e1 58 60 00 00");
    assert_eq!(
        mapping("arm", relaxed)[..3],
        text(&[(0, "$a"), (4, "$t"), (6, "$d")])[..]
    );
}

// ---- interworking ----------------------------------------------------------------

/// Named ELF symbols as `(name, value, st_info)`, including mapping symbols.
fn symbols(asm: &rsasm::assembler::Assembler) -> Vec<(String, u32, u8)> {
    let b = rsasm::output::elf::build(asm).expect("ELF output");
    let u16at = |o: usize| u16::from_le_bytes([b[o], b[o + 1]]) as usize;
    let u32at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let (shoff, shnum) = (u32at(0x20), u16at(0x30));
    let header = |i: usize| shoff + i * 40;
    let symtab = (0..shnum).find(|&i| u32at(header(i) + 4) == 2).unwrap();
    let strtab = u32at(header(u32at(header(symtab) + 24)) + 16);
    let (off, size) = (u32at(header(symtab) + 16), u32at(header(symtab) + 20));
    (16..size)
        .step_by(16)
        .filter_map(|e| {
            let name_at = strtab + u32at(off + e);
            let end = b[name_at..].iter().position(|&c| c == 0).unwrap() + name_at;
            let name = String::from_utf8_lossy(&b[name_at..end]).into_owned();
            let info = b[off + e + 12];
            (!name.is_empty()).then(|| (name, u32at(off + e + 4) as u32, info))
        })
        .collect()
}

const CALLS: &str = "        .arm
        .global armf
        .type   armf, %function
armf:   bl      thumbf
        blx     thumbf
        bl      armf2
        blx     armf2
        bl      ext
        blx     ext
        b       thumbf
        bx      lr
armf2:  bx      lr
        .thumb
        .thumb_func
thumbf: bl      armf
        blx     armf
        bl      thumbf2
        blx     thumbf2
        bl      ext
        blx     ext
        b.w     armf
        bx      lr
        .type   thumbf2, %function
thumbf2:
        bx      lr
plain:  bx      lr
        .data
        .word   thumbf, armf, thumbf2, plain
";

/// A call into the other instruction set becomes `blx`, and a `blx` that
/// stays in its set a call, where GNU as resolves the branch; a jump into
/// the other set, and anything global, is left to the linker.
#[test]
fn calls_between_arm_and_thumb() {
    assert_eq!(
        hex(&text_for("arm", CALLS)),
        "07 00 00 fa 06 00 00 fa 04 00 00 eb 03 00 00 fa fe ff ff eb fe ff ff fa \
         fe ff ff ea 1e ff 2f e1 1e ff 2f e1 ff f7 fe ff ff f7 fe ef 00 f0 09 f8 \
         00 f0 07 f8 ff f7 fe ff ff f7 fe ef ff f7 fe bf 70 47 70 47 70 47 00 bf"
    );
    let asm = assemble_for("arm", CALLS);
    let relocs: Vec<(u64, u32, String)> = asm
        .relocs
        .iter()
        .map(|r| {
            let name = r.symbol.map(|s| asm.display_name(s)).unwrap_or_default();
            (r.offset, r.kind, name)
        })
        .collect();
    let want: Vec<(u64, u32, String)> = [
        (0x10, 28, "ext"),
        (0x14, 28, "ext"),
        // A jump into Thumb needs a veneer, so it names the function.
        (0x18, 29, "thumbf"),
        (0x24, 10, "armf"),
        (0x28, 10, "armf"),
        (0x34, 10, "ext"),
        (0x38, 10, "ext"),
        (0x3c, 30, "armf"),
        // Data naming a function names the function, not its section.
        (0, 2, "thumbf"),
        (4, 2, "armf"),
        (8, 2, "thumbf2"),
        (0xc, 2, ".text"),
    ]
    .iter()
    .map(|&(o, k, n)| (o, k, n.to_string()))
    .collect();
    assert_eq!(relocs, want);
    // A Thumb function's address has its low bit set and its type is
    // `STT_FUNC`, whether `.thumb_func` or `.type` made it one.
    let syms = symbols(&asm);
    assert!(syms.contains(&("thumbf".into(), 0x25, 0x02)), "{syms:?}");
    assert!(syms.contains(&("thumbf2".into(), 0x43, 0x02)), "{syms:?}");
    assert!(syms.contains(&("armf".into(), 0, 0x12)), "{syms:?}");
    assert!(syms.contains(&("plain".into(), 0x44, 0x00)), "{syms:?}");
}

/// `.thumb_set` is `.set` with the alias marked as a Thumb function, so its
/// value carries the low bit a call through it needs and its type is
/// `STT_FUNC` — whatever the value was written as, and whichever instruction
/// set the code around it is in. A plain `.set` of a symbol carries the
/// source's marks onto the alias, which is GNU as's `copy_symbol_attributes`,
/// so an alias of an alias is a Thumb function too.
#[test]
fn thumb_set_marks_the_alias_as_a_thumb_function() {
    let asm = assemble_for(
        "arm",
        "        .thumb
tfun:   bx      lr
        .arm
afun:   bx      lr
        .globl  galias
        .thumb_set galias, tfun
        .thumb_set alias, tfun
        .thumb_set offset, tfun + 4
        .thumb_set fromarm, afun
        .thumb_set number, 0x100
        .set    plain, tfun
        .set    ofalias, alias
",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    let syms = symbols(&asm);
    let want = [
        ("alias", 1, 0x02),
        ("offset", 5, 0x02),
        ("fromarm", 5, 0x02),
        ("number", 0x101, 0x02),
        ("plain", 0, 0x00),
        ("ofalias", 1, 0x02),
        ("galias", 1, 0x12),
    ];
    for (name, value, info) in want {
        assert!(
            syms.contains(&(name.into(), value, info)),
            "{name}: {syms:?}"
        );
    }
}

/// Only an unconditional `bl` is a call; a conditional one is a jump, which
/// into Thumb is the linker's to make reach.
#[test]
fn conditional_branches_into_thumb_are_relocated() {
    let asm = assemble_for(
        "arm",
        "bleq tf\nbeq tf\nb tf\nbl tf\nbx lr\n.thumb\n.type tf, %function\ntf: bx lr\n",
    );
    assert_eq!(
        hex(&asm.section_bytes(rsasm::section::SectionId(0))[..16]),
        "fe ff ff 0b fe ff ff 0a fe ff ff ea 00 00 00 fa"
    );
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [29, 29, 29]);
}

/// When both encodings are available, an unresolved target promotes
/// an unsuffixed branch to 32 bits. An explicit `.n` keeps it narrow.
#[test]
fn thumb_branches_that_the_linker_must_resolve_are_32_bits() {
    let asm = assemble_for(
        "thumb",
        "b armf\nbeq armf\nb near\nnear: bx lr\n.arm\n.type armf, %function\narmf: bx lr\n",
    );
    assert_eq!(
        hex(&asm.section_bytes(rsasm::section::SectionId(0))[..12]),
        "ff f7 fe bf 3f f4 fe af ff e7 70 47"
    );
    let kinds: Vec<u32> = asm.relocs.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [30, 51]);
}

/// A flat binary makes the choice of `bl` or `blx` a linker would (see the
/// `arm-gas` cases in `tests/flat.rs`), but a jump into the other instruction
/// set takes a veneer only a linker builds.
#[test]
fn a_flat_binary_cannot_jump_into_thumb() {
    let src = "b tfunc\n.section .text.thumb, \"ax\"\n.thumb\n.thumb_func\ntfunc: bx lr\n";
    let asm = assemble_flat_for("arm", src, 0x8000);
    let e = asm.diags.render(&asm.sm, false);
    assert!(e.contains("ARM-to-Thumb veneer"), "{e}");
}

/// Thumb `adr` of a Thumb function sets the low bit, which takes the 32-bit
/// form, whether the function is defined before the `adr` or after it.
#[test]
fn thumb_adr_of_a_thumb_function() {
    assert_eq!(
        hex(&text_for(
            "thumb",
            ".thumb_func\nf: bx lr\nadr r0, f\nadr r1, g\n.p2align 2, 0\n.thumb_func\ng: bx lr\n"
        )),
        "70 47 af f2 03 00 0f f2 05 01 00 00 70 47 00 bf"
    );
}

/// The bit goes into the `adr`'s addend, not into the finished `S + A - P`:
/// `md_convert_frag`'s `exp.X_add_number |= 1` adds one only where the addend
/// is even, which shows where the function is at an odd address.
#[test]
fn thumb_adr_of_a_thumb_function_sets_the_bit_in_the_addend() {
    assert_eq!(
        hex(&text_for(
            "thumb",
            "adr r7, f\nadr r6, f + 1\nadr r5, f + 2\n.byte 1, 2, 3\n\
             .thumb_func\nf: .p2align 2, 0\nadr r4, f\nadr r3, f + 1\n\
             adr r2, f + 2\nbx lr\n"
        )),
        "0f f2 0c 07 0f f2 08 06 0f f2 06 05 01 02 03 00 \
         af f2 04 04 af f2 06 03 af f2 0a 02 70 47 00 bf"
    );
}

// ---- it blocks -----------------------------------------------------------------

/// Instructions in an `it` block take its condition, and the 16-bit
/// data-processing forms that set the flags outside a block leave them
/// alone inside one, so `addeq r0, r1, r2` is 16 bits and `addseq` 32.
#[test]
fn it_blocks() {
    let src = "f:      it      eq
        addeq   r0, r1, r2
        itt     ne
        addne   r0, r1, r2
        addsne  r0, r1, r2
        ite     cs
        movcs   r0, #1
        movcc   r0, #2
        itete   gt
        addgt   r0, #1
        suble   r0, #1
        mulgt   r0, r1, r0
        lslle   r0, r1, #2
        adds    r0, r1, r2
        add     r0, r1, r2
        it      mi
        bmi     f
        it      lt
        bxlt    lr
        itt     eq
        moveq   r0, r1
        bleq    f
        bx      lr
";
    assert_eq!(
        hex(&text_for("thumb", src)),
        "08 bf 88 18 1c bf 88 18 11 eb 02 00 2c bf 01 20 02 20 cb bf 01 30 01 38 \
         48 43 88 00 88 18 01 eb 02 00 48 bf ec e7 b8 bf 70 47 04 bf 08 46 ff f7 \
         e7 ff 70 47"
    );
    // In ARM code `it` is accepted and emits nothing.
    assert_eq!(
        hex(&text_for("arm", "it eq\naddeq r0, r1, r2\n")),
        "02 00 81 00"
    );
}

/// GNU as's rules for what an `it` block may hold, each with its reason.
#[test]
fn it_block_mistakes_are_refused() {
    let e = errors_for("thumb", "it eq\nadd r0, r1, r2\n");
    assert!(e.contains("not allowed in an `it` block"), "{e}");
    let e = errors_for("thumb", "it eq\naddne r0, r1, r2\n");
    assert!(e.contains("expects `eq` here"), "{e}");
    let e = errors_for("thumb", "ite eq\naddeq r0, r1\naddeq r0, r1\n");
    assert!(e.contains("expects `ne` here"), "{e}");
    let e = errors_for("thumb", "addeq r0, r1, r2\n");
    assert!(e.contains("takes an `it` block"), "{e}");
    let e = errors_for("thumb", "itt eq\nbeq x\naddeq r0, r1\nx: bx lr\n");
    assert!(e.contains("must be the last instruction"), "{e}");
    let e = errors_for("thumb", "itt eq\nmoveq pc, lr\naddeq r0, r1\n");
    assert!(e.contains("must be the last instruction"), "{e}");
    let e = errors_for("thumb", "itt eq\nit eq\naddeq r0, r1\n");
    assert!(e.contains("previous `it` block"), "{e}");
    let e = errors_for("thumb", "it al\nadd r0, r1, r2\n");
    assert!(e.contains("not allowed in an `it` block"), "{e}");
}

/// The bytes and the diagnostics of a source assembled with
/// `-mimplicit-it=<mode>`: a mode that does not make a block up warns in ARM
/// code rather than refusing the line, so both are worth looking at.
fn implicit_it(arch: &str, mode: ImplicitIt, src: &str) -> (String, String) {
    let a = rsasm::arch::lookup(arch).expect("backend in this build");
    let mut asm = Assembler::new(a, Options::new().with_implicit_it(mode));
    asm.assemble_str("test.s", src);
    asm.finish();
    let diags = asm.diags.render(&asm.sm, false);
    if asm.diags.has_errors() {
        return (String::new(), diags);
    }
    (hex(&asm.section_bytes(rsasm::section::SectionId(0))), diags)
}

/// The `it` block GNU as makes up for a conditional Thumb instruction that
/// has none of its own, and how the instructions after it join that block
/// rather than getting one each.
#[test]
fn an_implicit_it_block_is_made_up_and_grown() {
    let bytes = |src| implicit_it("thumb", ImplicitIt::Thumb, src).0;
    // One instruction is `it`; a second with the same condition makes it
    // `itt`, and one with the inverse makes it `ite`.
    assert_eq!(bytes("moveq r0, r1\n"), "08 bf 08 46");
    assert_eq!(
        bytes("addeq r0, r1, r2\naddeq r0, r1, r2\n"),
        "04 bf 88 18 88 18"
    );
    assert_eq!(
        bytes("addeq r0, r1, r2\naddne r0, r1, r2\n"),
        "0c bf 88 18 88 18"
    );
    assert_eq!(
        bytes("addne r0, r1, r2\naddeq r0, r1, r2\n"),
        "14 bf 88 18 88 18"
    );
    // Four is a block's limit, so a fifth starts another.
    let five = "addeq r0, r1, r2\n".repeat(5);
    assert_eq!(bytes(&five), "01 bf 88 18 88 18 88 18 88 18 08 bf 88 18");
    // The letters follow each instruction's own condition, and the width
    // follows the block: the 16-bit `add` of three low registers sets the
    // flags outside a block and not inside one.
    assert_eq!(
        bytes("addeq r0, r1, r2\naddne r3, r4, r5\naddeq r6, r7, r8\n"),
        "0a bf 88 18 63 19 07 eb 08 06"
    );
    // A `nop`, a `bkpt` and a `udf` mean nothing to a condition, so they
    // join with the block's own and keep it open.
    assert_eq!(
        bytes("addeq r0, r1, r2\nnop\naddeq r0, r1, r2\n"),
        "02 bf 88 18 00 bf 88 18"
    );
    assert_eq!(
        bytes("addeq r0, r1, r2\nbkpt 1\nudf #2\naddeq r0, r1, r2\n"),
        "01 bf 88 18 01 be 02 de 88 18"
    );
    // Anything else unconditional ends the block, and so does a label, a
    // written `it`, and an instruction whose condition is neither the
    // block's nor its inverse.
    assert_eq!(
        bytes("addeq r0, r1, r2\nadd r0, r1, r2\naddeq r0, r1, r2\n"),
        "08 bf 88 18 01 eb 02 00 08 bf 88 18"
    );
    assert_eq!(
        bytes("addeq r0, r1, r2\nlbl:\naddeq r0, r1, r2\n"),
        "08 bf 88 18 08 bf 88 18"
    );
    assert_eq!(
        bytes("addeq r0, r1, r2\nit ne\naddne r3, r4, r5\n"),
        "08 bf 88 18 18 bf 63 19"
    );
    assert_eq!(
        bytes("addeq r0, r1, r2\nbgt lbl\nlbl: nop\n"),
        "08 bf 88 18 ff dc 00 bf"
    );
    // A conditional branch needs no block of its own, and joins one that is
    // open as its last instruction: inside it the branch is the encoding
    // with no condition field.
    assert_eq!(
        bytes("addeq r0, r1, r2\nbeq lbl\naddeq r0, r1, r2\nlbl: nop\n"),
        "04 bf 88 18 01 e0 08 bf 88 18 00 bf"
    );
    // An instruction with only a 32-bit encoding, and a literal load, are
    // predicated the same way.
    assert_eq!(bytes("addseq r0, r1, r2\n"), "08 bf 11 eb 02 00");
    assert_eq!(
        bytes("ldreq r0, =0x12345678\n.ltorg\n"),
        "08 bf 00 48 78 56 34 12"
    );
}

/// What each mode makes of a conditional instruction that has no block, in
/// each instruction set. Only Thumb can have one made up; ARM code needs
/// none, so the modes that do not accept it there warn instead.
#[test]
fn the_implicit_it_modes() {
    for mode in [ImplicitIt::Never, ImplicitIt::Arm] {
        let (_, e) = implicit_it("thumb", mode, "addeq r0, r1, r2\n");
        assert!(e.contains("takes an `it` block"), "{e}");
    }
    for mode in [ImplicitIt::Thumb, ImplicitIt::Always] {
        let (b, e) = implicit_it("thumb", mode, "addeq r0, r1, r2\n");
        assert_eq!(b, "08 bf 88 18");
        assert_eq!(e, "");
    }
    for mode in [ImplicitIt::Never, ImplicitIt::Thumb] {
        let (b, e) = implicit_it("arm", mode, "addeq r0, r1, r2\n");
        assert_eq!(b, "02 00 81 00");
        assert!(e.contains("conditional outside an `it` block"), "{e}");
        let (b, e) = implicit_it("arm", mode, ".syntax divided\naddeq r0, r1, r2\n");
        assert_eq!(b, "02 00 81 00");
        assert_eq!(e, "");
    }
    for mode in [ImplicitIt::Arm, ImplicitIt::Always] {
        let (b, e) = implicit_it("arm", mode, "addeq r0, r1, r2\n");
        assert_eq!(b, "02 00 81 00");
        assert_eq!(e, "");
    }
    // The warning is about a block, so an `it` in ARM code silences it, and
    // an instruction with no condition never had one to warn about.
    let (_, e) = implicit_it("arm", ImplicitIt::Never, "it eq\naddeq r0, r1, r2\n");
    assert_eq!(e, "");
    let (_, e) = implicit_it("arm", ImplicitIt::Never, "add r0, r1, r2\n");
    assert_eq!(e, "");
    let (_, e) = implicit_it(
        "arm",
        ImplicitIt::Never,
        "itt eq\naddeq r0, r1, r2\naddeq r3, r4, r5\naddeq r6, r7, r8\n",
    );
    assert!(e.contains("conditional outside an `it` block"), "{e}");
    assert_eq!(e.matches("conditional outside").count(), 1, "{e}");
}

/// A made-up block ends where the instruction set changes, which is a
/// deliberate difference from GNU as: `now_pred` is part of each section's
/// state there rather than each instruction set's, so GNU as counts the A32
/// instruction after a `.arm` into the block and leaves the Thumb
/// instruction after that outside it and unconditional. The bytes here are
/// each instruction's own, so only where the `it` instructions fall is
/// asserted.
#[test]
fn an_implicit_it_block_ends_at_an_instruction_set_switch() {
    let (b, _) = implicit_it(
        "thumb",
        ImplicitIt::Always,
        "addeq r0, r1, r2\n.arm\naddeq r0, r1, r2\n.thumb\naddeq r0, r1, r2\n",
    );
    // `it eq` is `bf08`, so each Thumb instruction has one of its own and
    // the A32 word between them is predicated by its own condition field.
    assert_eq!(b.matches("08 bf").count(), 2, "{b}");
    assert!(b.starts_with("08 bf 88 18 "), "{b}");
    assert!(b.contains(" 02 00 81 00 08 bf 88 18"), "{b}");
}

// ---- the position-independent operands ---------------------------------------

/// The relocations of an assembled source, as `(offset, type, addend)`.
fn relocs(arch: &str, src: &str) -> Vec<(u64, u32, i64)> {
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

const R_ARM_ABS32: u32 = 2;
const R_ARM_CALL: u32 = 28;
const R_ARM_JUMP24: u32 = 29;
const R_ARM_GOTOFF32: u32 = 24;
const R_ARM_BASE_PREL: u32 = 25;
const R_ARM_GOT_BREL: u32 = 26;
const R_ARM_SBREL32: u32 = 9;
const R_ARM_TARGET1: u32 = 38;
const R_ARM_TARGET2: u32 = 41;
const R_ARM_GOT_PREL: u32 = 96;
const R_ARM_MOVW_ABS_NC: u32 = 43;
const R_ARM_MOVT_ABS: u32 = 44;
const R_ARM_MOVW_PREL_NC: u32 = 45;
const R_ARM_MOVT_PREL: u32 = 46;
const R_ARM_THM_MOVW_ABS_NC: u32 = 47;
const R_ARM_THM_MOVT_PREL: u32 = 50;

/// `.word sym(GOT)` and its relatives, with the addend after the suffix the
/// way GNU as reads it. `(PLT)` in data is the plain absolute reference: GNU
/// as asks for `R_ARM_PLT32` there and emits the symbol itself.
#[test]
fn the_got_suffixes_in_data() {
    let src = "        .word sym(GOT)
        .word sym(GOTOFF) + 4
        .word sym(GOT_PREL) - 4
        .word 8 + sym(GOT)
        .word sym(PLT)
        .long sym(got)
";
    assert_eq!(
        relocs("arm", src),
        vec![
            (0, R_ARM_GOT_BREL, 0),
            (4, R_ARM_GOTOFF32, 4),
            (8, R_ARM_GOT_PREL, -4),
            (12, R_ARM_GOT_BREL, 8),
            (16, R_ARM_ABS32, 0),
            (20, R_ARM_GOT_BREL, 0),
        ]
    );
}

/// A four-byte reference to `_GLOBAL_OFFSET_TABLE_` is the distance from the
/// field to the GOT however it was written, so the difference against the
/// label of the `add` that follows it is the addend the linker wants.
#[test]
fn the_address_of_the_global_offset_table() {
    let src = "f:      nop
        nop
        .word _GLOBAL_OFFSET_TABLE_
        .word _GLOBAL_OFFSET_TABLE_ + 4
        .word _GLOBAL_OFFSET_TABLE_ - (f + 4)
";
    assert_eq!(
        relocs("arm", src),
        vec![
            (8, R_ARM_BASE_PREL, 0),
            (12, R_ARM_BASE_PREL, 4),
            (16, R_ARM_BASE_PREL, 12),
        ]
    );
}

/// `(plt)` on a branch target leaves the branch exactly as it was: GNU as
/// writes `R_ARM_CALL` and `R_ARM_JUMP24` for it, and resolves a branch to a
/// local label in the same section however it was written.
#[test]
fn a_plt_suffix_on_a_branch_target() {
    let src = "f:      bl sym(PLT)
        b sym(PLT)
        bl f(PLT)
";
    assert_eq!(
        relocs("arm", src),
        vec![(0, R_ARM_CALL, -8), (4, R_ARM_JUMP24, -8)]
    );
    assert_eq!(
        hex(&text_for("arm", src)),
        "fe ff ff eb fe ff ff ea fc ff ff eb"
    );
}

/// The halves of an address. The field holds the addend, not the half of it:
/// the relocations are `REL`, so the linker adds the symbol before splitting.
/// A value that is already a number is split here instead.
#[test]
fn the_halves_of_an_address() {
    let src = "        movw r0, #:lower16:sym
        movt r0, #:upper16:sym + 4
        movw r1, #:lower16:0x12345678
        movt r1, #:upper16:0x12345678
";
    assert_eq!(
        relocs("arm", src),
        vec![(0, R_ARM_MOVW_ABS_NC, 0), (4, R_ARM_MOVT_ABS, 4)]
    );
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 00 00 e3 04 00 40 e3 78 16 05 e3 34 12 41 e3"
    );
}

/// The three words whose meaning the platform ABI settles rather than the
/// assembler: the static-base offset, and the two the ABI leaves a platform
/// to define. GNU as reads them in `.word` and `.long` only, as it reads the
/// GOT suffixes.
#[test]
fn the_abi_defined_words() {
    let src = "        .word sym(TARGET1)
        .word sym(target2)
        .long sym(SBREL)
        .word sym(TARGET1) + 4
";
    assert_eq!(
        relocs("arm", src),
        vec![
            (0, R_ARM_TARGET1, 0),
            (4, R_ARM_TARGET2, 0),
            (8, R_ARM_SBREL32, 0),
            (12, R_ARM_TARGET1, 4),
        ]
    );
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 00 00 00 00 00 00 00 00 00 00 00 04 00 00 00"
    );
    // The suffix goes nowhere else, and no difference has a relocation.
    let e = errors_for("arm", " .short sym(SBREL)\n");
    assert!(e.contains("`(sbrel)` is not a relocation modifier"), "{e}");
    let e = errors_for("arm", " bl sym(TARGET1)\n");
    assert!(e.contains("unrecognized relocation suffix"), "{e}");
    let e = errors_for("arm", " .word sym(SBREL) - .\n");
    assert!(e.contains("no relocation for a difference"), "{e}");
}

/// A half of a difference against a label in the same section is the
/// PC-relative pair, whose addend makes up for the field's own address.
#[test]
fn the_halves_of_an_address_measured_from_a_label() {
    let src = "f:      nop
        nop
        movw r0, #:lower16:(sym - f)
        movt r0, #:upper16:(sym - f)
";
    assert_eq!(
        relocs("arm", src),
        vec![(8, R_ARM_MOVW_PREL_NC, 8), (12, R_ARM_MOVT_PREL, 12)]
    );
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 f0 20 e3 00 f0 20 e3 08 00 00 e3 0c 00 40 e3"
    );
}

/// Thumb has its own four, and the same rules.
#[test]
fn the_halves_of_an_address_in_thumb() {
    let src = "f:      movw r0, #:lower16:sym
        movt r0, #:upper16:(sym - f)
";
    assert_eq!(
        relocs("thumb", src),
        vec![(0, R_ARM_THM_MOVW_ABS_NC, 0), (4, R_ARM_THM_MOVT_PREL, 4)]
    );
    assert_eq!(hex(&text_for("thumb", src)), "40 f2 00 00 c0 f2 04 00");
}

/// What GNU as refuses, refused here too: the suffix only where it reads one,
/// the half that matches the instruction, and an addend the sixteen bits hold.
#[test]
fn the_relocation_operands_gnu_as_refuses() {
    let e = errors_for("arm", " ldr r0, =sym(GOT)\n .ltorg\n");
    assert!(e.contains("unexpected token"), "{e}");
    let e = errors_for("arm", " bl sym(GOT)\n");
    assert!(e.contains("unrecognized relocation suffix"), "{e}");
    let e = errors_for("arm", " adr r0, sym(PLT)\n");
    assert!(e.contains("unexpected token"), "{e}");
    let e = errors_for("arm", " .short sym(GOT)\n");
    assert!(e.contains("`(got)` is not a relocation modifier"), "{e}");
    let e = errors_for("arm", " .word sym(GoT)\n");
    assert!(e.contains("unrecognized relocation suffix"), "{e}");
    let e = errors_for("arm", " .word sym(GOTFUNCDESC)\n");
    assert!(e.contains("unrecognized relocation suffix"), "{e}");
    let e = errors_for("arm", " movw r0, #:upper16:sym\n");
    assert!(e.contains("`:upper16:` is not allowed in `movw`"), "{e}");
    let e = errors_for("arm", " movt r0, #:lower16:sym\n");
    assert!(e.contains("`:lower16:` is not allowed in `movt`"), "{e}");
    let e = errors_for("arm", " mov r0, #:lower16:sym\n");
    assert!(e.contains("found a `:lower16:` value"), "{e}");
    let e = errors_for("arm", " movw r0, #:lower16:sym + 0x8000\n");
    assert!(e.contains("does not fit"), "{e}");
    let e = errors_for("arm", " movw r0, #:lower16:(f - sym)\nf: bx lr\n");
    assert!(e.contains("cannot be relocated"), "{e}");
    let e = errors_for("arm", " .word sym(GOT) - .\n");
    assert!(e.contains("no relocation for a difference"), "{e}");
}

// ---- the thread-local operands ------------------------------------------------

/// The relocations of an assembled source, as `(offset, type)`: a marker
/// relocation's addend is not written anywhere, so only where it is and what
/// it is say anything.
fn reloc_kinds(arch: &str, src: &str) -> Vec<(u64, u32)> {
    relocs(arch, src)
        .into_iter()
        .map(|(o, k, _)| (o, k))
        .collect()
}

const R_ARM_TLS_GOTDESC: u32 = 90;
const R_ARM_TLS_CALL: u32 = 91;
const R_ARM_TLS_DESCSEQ: u32 = 92;
const R_ARM_THM_TLS_CALL: u32 = 93;
const R_ARM_TLS_GD32: u32 = 104;
const R_ARM_TLS_LDM32: u32 = 105;
const R_ARM_TLS_LDO32: u32 = 106;
const R_ARM_TLS_IE32: u32 = 107;
const R_ARM_TLS_LE32: u32 = 108;
const R_ARM_THM_TLS_DESCSEQ: u32 = 129;

/// The access models in data, and the distance from the `add` a compiler
/// writes after the general-dynamic one, which is an addend: it is a number
/// once the two labels are placed, and `x` is still what is relocated.
#[test]
fn the_thread_local_suffixes_in_data() {
    let src = "f:      nop
.LPIC0: nop
        .word x(TLSGD) + (. - .LPIC0 - 8)
        .word x(TLSLDM), x(TLSLDO), x(GOTTPOFF), x(TPOFF), x(tlsdesc)
";
    assert_eq!(
        relocs("arm", src),
        vec![
            (8, R_ARM_TLS_GD32, -4),
            (12, R_ARM_TLS_LDM32, 0),
            (16, R_ARM_TLS_LDO32, 0),
            (20, R_ARM_TLS_IE32, 0),
            (24, R_ARM_TLS_LE32, 0),
            (28, R_ARM_TLS_GOTDESC, 0),
        ]
    );
    assert_eq!(&hex(&text_for("arm", src))[24..35], "fc ff ff ff");
}

/// GNU as leaves `x(TLSLDO) + 4` as the variable's offset plus four when it
/// is defined here, and `x(TLSLDM) + 4` as zero when four is where it is.
#[test]
fn the_thread_local_fields_gnu_as_writes() {
    let src = "        .word y(TLSLDO) + 4, y(TLSLDM) + 4, y(TLSLDM) + 8, y(TLSGD) + 4
        .section .tdata, \"awT\", %progbits
        .word 0
y:      .word 1
";
    assert_eq!(
        hex(&text_for("arm", src)),
        "08 00 00 00 00 00 00 00 08 00 00 00 04 00 00 00"
    );
}

/// `(tlscall)` gives a branch the descriptor call's relocation and leaves its
/// displacement zero, and `.tlsdescseq` marks the instruction after it.
#[test]
fn a_tlscall_suffix_and_the_descriptor_sequence() {
    let src = "        bl x(tlscall)
        blx x(tlscall)
        .tlsdescseq x
        add r0, pc, r0
";
    assert_eq!(
        reloc_kinds("arm", src),
        vec![
            (0, R_ARM_TLS_CALL),
            (4, R_ARM_TLS_CALL),
            (8, R_ARM_TLS_DESCSEQ)
        ]
    );
    assert_eq!(
        hex(&text_for("arm", src)),
        "00 00 00 eb 00 00 00 fa 00 00 8f e0"
    );
    let src = "        bl x(tlscall)
        .tlsdescseq x
        add r0, pc
        nop
";
    assert_eq!(
        reloc_kinds("thumb", src),
        vec![(0, R_ARM_THM_TLS_CALL), (4, R_ARM_THM_TLS_DESCSEQ)]
    );
    assert_eq!(hex(&text_for("thumb", src)), "00 f0 00 f8 78 44 00 bf");
}

/// What GNU as refuses about them, refused here too.
#[test]
fn the_thread_local_operands_gnu_as_refuses() {
    let e = errors_for("arm", " .word x(TLSGD)\n .data\nx: .word 0\n");
    assert!(e.contains("as a thread-local variable"), "{e}");
    let e = errors_for("arm", " .type x, %function\n .word x(TPOFF)\n");
    assert!(e.contains("`x` is a function"), "{e}");
    let e = errors_for("arm", " nop\n .tlsdescseq x\n");
    assert!(e.contains("covers the 4 bytes after it"), "{e}");
    let e = errors_for("thumb", " nop\n .tlsdescseq x\n nop\n");
    assert!(e.contains("only 2 follow"), "{e}");
    let e = errors_for("arm", " .tlsdescseq 4\n nop\n");
    assert!(e.contains("expects a symbol"), "{e}");
    let e = errors_for("arm", " bl x(TLSGD)\n");
    assert!(e.contains("unrecognized relocation suffix"), "{e}");
    let e = errors_for("arm", " bl x(tlscall) + 4\n");
    assert!(e.contains("nothing may follow"), "{e}");
}

#[test]
fn it_blocks_resume_only_in_their_own_instruction_stream() {
    let bytes = |src| implicit_it("thumb", ImplicitIt::Thumb, src).0;
    // A label in another section cannot be reached in the middle of
    // .text's IT block. The following NOP is still its second instruction.
    assert_eq!(
        bytes("addsgt r0, r7, r6\n.pushsection .other,\"ax\"\nthere:\n.previous\nnop\n"),
        "c4 bf 17 eb 06 00 00 bf"
    );
    // An independent block in the pushed section must leave the first
    // halfword in .text available for widening on return.
    assert_eq!(
        bytes(
            "addsgt r1, r4, r6\n.pushsection .other,\"ax\"\nbne ext0\nbleq ext1\n.popsection\naddgt r8, r9, r8\n"
        ),
        "c4 bf 14 eb 06 01 c8 44"
    );
    assert_eq!(
        bytes("ite eq\nmoveq r0,r1\n.data\nval: .byte 42\n.text\nmovne r0,r2\n"),
        "0c bf 08 46 10 46"
    );
    assert_eq!(
        bytes("it eq\n.pushsection .other,\"ax\"\nnop\n.popsection\nmoveq r0,r1\n"),
        "08 bf 08 46"
    );
}

#[test]
fn thumb_pc_loads_and_table_branches_end_it_blocks() {
    for (ins, expected) in [
        ("popeq {r1,pc}", "02 bd"),
        ("ldmeq r0!, {r1,pc}", "b0 e8 02 80"),
        ("tbbeq [r0,r1]", "d0 e8 01 f0"),
        ("tbheq [r0,r1,lsl #1]", "d0 e8 11 f0"),
    ] {
        let e = errors_for("thumb", &format!("itt eq\n{ins}\nmoveq r0, r1"));
        assert!(e.contains("last instruction"), "{ins}: {e}");
        let (code, diags) =
            implicit_it("thumb", ImplicitIt::Thumb, &format!("{ins}\nmoveq r0, r1"));
        assert_eq!(
            code,
            format!("08 bf {expected} 08 bf 08 46"),
            "{ins}: {diags}"
        );
    }
    let (code, diags) = implicit_it("thumb", ImplicitIt::Thumb, "popeq {r1}\nmoveq r0, r1");
    assert_eq!(code, "04 bf 02 bc 08 46", "{diags}");
}

#[test]
fn register_aliases_follow_arm_thumb_and_vector_registers() {
    for (target, src, expanded) in [
        ("arm", "base .req r2\nldr r0,[base,#4]", "ldr r0,[r2,#4]"),
        (
            "thumb",
            "tmp .req r4\nback .req tmp\n.unreq tmp\npush {back,lr}",
            "push {r4,lr}",
        ),
        (
            "arm",
            "acc .req d3\nvadd.f64 acc,d1,d2",
            "vadd.f64 d3,d1,d2",
        ),
        (
            "thumb",
            ".arch armv8.1-m.main\n.arch_extension mve\nvec .req q7\nvadd.i8 vec,q5,q6",
            ".arch armv8.1-m.main\n.arch_extension mve\nvadd.i8 q7,q5,q6",
        ),
    ] {
        assert_eq!(text_for(target, src), text_for(target, expanded));
    }
    assert!(errors_for("arm", ".unreq missing").contains("unknown register alias"));
}
