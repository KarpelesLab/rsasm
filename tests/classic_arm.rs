//! Early ARM and Thumb encodings, checked with arm-none-eabi-as 2.47.
#![cfg(feature = "arm")]

mod common;
use common::*;

#[test]
fn early_profiles_select_the_instruction_set() {
    for (old, new, insn) in [
        ("armv1", "armv2", "mul r1,r2,r3"),
        ("armv2", "armv2a", "swp r0,r1,[r2]"),
        ("armv2s", "armv3", "mrs r0,cpsr"),
        ("armv3", "armv3m", "smull r0,r1,r2,r3"),
        ("armv3m", "armv4", "ldrh r0,[r1]"),
        ("armv4xm", "armv4", "smull r0,r1,r2,r3"),
        ("armv4", "armv4t", "bx lr"),
        ("armv4txm", "armv4t", "smull r0,r1,r2,r3"),
    ] {
        errors_for(old, insn);
        assert_eq!(text_for(new, insn).len(), 4);
    }
    errors_for("armv4", ".thumb\nmovs r0,#7");
    errors_for("armv4t", "vadd.i32 q0,q1,q2");
    errors_for("armv4t", "mov r0,#0x1234");
    errors_for("thumbv4t", "mov r0,r1");
    assert_eq!(
        hex(&text_for("thumbv4txm", "movs r0,r1\nmov r8,r4")),
        "08 00 a0 46"
    );
}

#[test]
fn status_writes_use_the_26_bit_psr_field() {
    assert_eq!(
        hex(&text_for(
            "armv1",
            "teqp r0,r1\ncmpnep r2,#1\ntstp r2,r3\ncmnp r0,r1"
        )),
        "01 f0 30 e1 01 f0 52 13 03 f0 12 e1 01 f0 70 e1"
    );
    errors_for("thumbv4t", "teqp r0,r1");
    errors_for("armv3", "cmppne r0,r1");
}

#[test]
fn padding_and_literal_loads_use_early_encodings() {
    assert_eq!(
        hex(&text_for("armv2", "nop\n.p2align 3")),
        "00 00 a0 e1 00 00 a0 e1"
    );
    assert_eq!(
        hex(&text_for("thumbv4t", "nop\n.p2align 3")),
        "c0 46 c0 46 c0 46 c0 46"
    );
    assert_eq!(
        hex(&text_for("thumbv4t", "ldr r0,=3\n.ltorg")),
        "00 48 00 00 03 00 00 00"
    );
    for src in [
        "b dest\n.space 2100\ndest:",
        "beq dest\n.space 260\ndest:",
        "ldr r0,=42\n.space 1100\n.ltorg",
        "bl dest\n.space 4194304\ndest:",
    ] {
        errors_for("thumbv4t", src);
    }
}

#[test]
fn early_thumb_branches_and_interworking_relocations() {
    let src = "b external\nbeq external\nbl dest\n.arm\n.type dest,%function\ndest: bx lr";
    let asm = assemble_for("thumbv4t", src);
    assert_eq!(
        hex(&text_for("thumbv4t", src)),
        "fe e7 fe d0 ff f7 fe ff 1e ff 2f e1"
    );
    assert_eq!(
        asm.relocs
            .iter()
            .map(|r| (r.offset, r.kind))
            .collect::<Vec<_>>(),
        [(0, 102), (2, 103), (4, 10), (8, 40)]
    );
    assert!(
        assemble_flat_for(
            "thumbv4t",
            "bl dest\n.arm\n.type dest,%function\ndest: bx lr",
            0
        )
        .diags
        .has_errors()
    );
    assert_eq!(
        hex(&text_for(
            "armv4t",
            "bl dest\n.thumb\n.thumb_func\ndest: bx lr"
        )),
        "fe ff ff eb 70 47 c0 46"
    );
}

#[test]
fn thumb1_divided_spelling_and_unified_switch() {
    let src = ".syntax divided
        mov r0,r1
        mov r8,r1
        mov r1,#42
        add r0,r1
        add r0,r1,r2
        add r1,sp,#4
        sub sp,#4
        sub r0,#4
        lsl r0,r1,#3
        and r3,r2
        neg r0,r1
        mul r0,r1
        mvn r0,r1
        ldsb r0,[r1,r2]
        ldsh r0,[r1,r2]
        .syntax unified
        movs r0,r1";
    assert_eq!(
        hex(&text_for("thumbv4t", src)),
        "08 1c 88 46 2a 21 40 18 88 18 01 a9 81 b0 04 38 c8 00 13 40 48 42 48 43 c8 43 88 56 88 5e 08 00"
    );
    errors_for("thumbv4t", ".syntax divided\n.syntax unified\nmov r0,#7");
    errors_for("thumbv4t", ".syntax bogus\nmovs r0,#7");
}

#[test]
fn divided_arm_conditions_precede_suffixes() {
    let src = ".syntax divided
        addeqs r0,r1,#1
        ldreqb r0,[r1]
        streqh r0,[r1]
        ldmeqia r0!,{r1,r2}
        movnes r0,r1
        cmpeqs r1,#5
        .syntax unified
        addseq r0,r1,1";
    assert_eq!(
        hex(&text_for("arm", src)),
        "01 00 91 02 00 00 d1 05 b0 00 c1 01 06 00 b0 08 01 00 b0 11 05 00 51 03 01 00 91 02"
    );
    for insn in [
        "addseq r0,r1,#1",
        "ldrbeq r0,[r1]",
        "ldmiaeq r0!,{r1,r2}",
        "mov r0,42",
        "ldr r0,[r1,4]",
        "mov r0,r1,lsr 2",
        "b.w .",
    ] {
        errors_for("arm", &format!(".syntax divided\n{insn}"));
    }
}

#[test]
fn divided_thumb_keeps_the_original_grammar_on_thumb2() {
    let src = ".syntax divided
        mov r0,#8
        add r0,r1,#4
        mov r0,r1
        stmia r0,{r1,r2}
        ldmia r0!,{r0,r1}
        nop
        it eq
        nop
        rsbs r1,r2,#0
        .syntax unified
        rsbs r1,r2,#0
        mov r0,r1
        nop";
    assert_eq!(
        hex(&text_for("thumb", src)),
        "08 20 08 1d 08 1c 06 c0 03 c8 c0 46 08 bf c0 46 d2 f1 00 01 51 42 08 46 00 bf"
    );
    for insn in [
        "mov r1,8",
        "mov.w r0,#7",
        "adds r0,r1,#1",
        "ands r0,r1",
        "mov r8,#7",
        "ldr r8,=7",
        "ldr r1,[r2,#128]",
        "add r0,r1,r2,lsl #2",
        "stmdb r1!,{r2,r3}",
        "teq r1,r2",
        "it eq\nmoveq r0,r1",
        "nop {3}",
    ] {
        errors_for("thumb", &format!(".syntax divided\n{insn}"));
    }
}
