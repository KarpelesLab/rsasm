//! The 8-bit dialect, which the 6502, Z80 and 8080 backends read by default.
//!
//! Reference images were produced by the reference assembler named in
//! its case, from the same source, by `tools/xas-diff/run.sh`'s recipes:
//! cc65's ca65 with ld65 for the 6502, GNU as for the Z80 linked at address 0,
//! vasm's oldstyle syntax for both, and the Macro Assembler AS with p2bin for
//! the 8080. The corpora there are the full check; these keep the rules that
//! are easiest to break in the hermetic suite.

#![cfg(feature = "retro")]

mod common;

use common::hex;
use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::section::SectionId;

struct Case {
    name: &'static str,
    /// Which assembler produced `bytes`.
    reference: &'static str,
    src: &'static str,
    bytes: &'static str,
}

/// Assembles `src` the way `rsasm -a <arch> -f bin` does: in the backend's
/// default dialect, as a flat image at address 0.
fn assemble(archname: &str, src: &str) -> Assembler {
    let a = arch::lookup(archname).expect("backend is compiled in");
    let options = Options::new()
        .with_dialect(a.default_dialect())
        .with_relocatable(false);
    let mut asm = Assembler::new(a, options);
    asm.assemble_str("test.s", src);
    asm.finish();
    asm
}

#[track_caller]
fn check(archname: &str, cases: &[Case]) {
    for case in cases {
        let asm = assemble(archname, case.src);
        assert!(
            !asm.diags.has_errors(),
            "{}: {}",
            case.name,
            asm.diags.render(&asm.sm, false)
        );
        let got = hex(&asm.section_bytes(SectionId(0)));
        assert_eq!(
            got, case.bytes,
            "\n  {archname}: {}\n  want ({}): {}\n   got: {got}",
            case.name, case.reference, case.bytes
        );
    }
}

#[track_caller]
fn errors(archname: &str, src: &str) -> String {
    let asm = assemble(archname, src);
    assert!(asm.diags.has_errors(), "expected an error:\n{src}");
    asm.diags.render(&asm.sm, false)
}

#[test]
fn mos6502_source_matches_its_references() {
    check(
        "6502",
        &[
            Case {
                name: "immediates, zero page and absolute",
                reference: "ca65 2.19",
                src: r#"        lda #$12
        lda $12
        lda $1234,x
        lda ($12),y
        ldx $12,y
        jmp ($1234)
        asl a
"#,
                bytes: "a9 12 a5 12 bd 34 12 b1 12 b6 12 6c 34 12 0a",
            },
            Case {
                name: "zero page chosen as ca65 chooses it",
                reference: "ca65 2.19",
                src: r#"ptr     = $80
        .org $0200
start:  lda ptr
        lda (ptr),y
        lda later
        lda a:ptr
        ldx z:later
        lda <start
        lda #>start
        jmp start
later   = $40
"#,
                bytes: "a5 80 b1 80 ad 40 00 ad 80 00 a6 40 a5 00 a9 02 4c 00 02",
            },
            Case {
                name: "a label org placed in the zero page",
                reference: "ca65 2.19",
                src: r#"        .org $0010
var:    .byte 0
        lda var
        lda fwd
fwd:    rts
"#,
                bytes: "00 a5 10 ad 16 00 60",
            },
            Case {
                name: "ca65 data directives",
                reference: "ca65 2.19",
                src: r#"        .org $c000
        .byte 1, $02, %11, 'a', "bc"
        .word $1234, *, *
        .dbyt $1234
        .res 2, $ff
        .asciiz "ok"
        .lobytes main
        .hibytes main
main:   rts
"#,
                bytes: "01 02 03 61 62 63 34 12 08 c0 0a c0 12 34 ff ff 6f 6b 00 15 c0 60",
            },
            Case {
                name: "a ca65 macro",
                reference: "ca65 2.19",
                src: r#"        .macro  load val, addr
        lda #val
        sta addr
        .endmacro
        load 1, $0200
lda #2
"#,
                bytes: "a9 01 8d 00 02 a9 02",
            },
            Case {
                name: "vasm labels without colons",
                reference: "vasm oldstyle",
                src: r#"        org $c000
reset   ldx #0
loop    lda msg,x
        beq done
        inx
        bne loop
done    rts
msg     byte "HI",0
"#,
                bytes: "a2 00 bd 0b c0 f0 03 e8 d0 f8 60 48 49 00",
            },
        ],
    );
}

#[test]
fn z80_source_matches_its_references() {
    check(
        "z80",
        &[
            Case {
                name: "Zilog operands and numbers",
                reference: "GNU as 2.47",
                src: r#"        ld a,(ix+5)
        ld (iy-3),0FFh
        ex af,af'
        ld hl,$1234
        ld de,1234h
        ld a,%1010
        jp (ix)
        rst 38h
        in a,(c)
        ld a,ixh
        LD B,(IX+1)
"#,
                bytes: "dd 7e 05 fd 36 fd ff 08 21 34 12 11 34 12 3e 0a dd e9 ff ed 78 dd 7c dd 46 01",
            },
            Case {
                name: "Zilog data directives and DEFL",
                reference: "GNU as 2.47",
                src: r#"n       defl 1
        ld a,n
n       defl n+1
        ld a,n
        db 1,"ab",'c'
        dw msg,$
        defs 2,$aa
msg:    defm "xy"
"#,
                bytes: "3e 01 3e 02 01 61 62 63 0e 00 0a 00 aa aa 78 79",
            },
            Case {
                name: "a CP/M program with org and colonless labels",
                reference: "vasm oldstyle",
                src: r#"bdos    equ 5
        org 100h
start   ld de,msg
        ld c,9
        call bdos
        ret
msg     db 'Hi$'
"#,
                bytes: "11 09 01 0e 09 cd 05 00 c9 48 69 24",
            },
            Case {
                name: "org pads between pieces of a ROM",
                reference: "vasm oldstyle",
                src: r#"        org 0
        jp reset
        org 8
reset   di
        out (c),0
"#,
                bytes: "c3 08 00 00 00 00 00 00 f3 ed 71",
            },
        ],
    );
}

#[test]
fn i8080_source_matches_its_references() {
    check(
        "i8080",
        &[
            Case {
                name: "an Intel program",
                reference: "AS 1.42 bld311",
                src: r#"BDOS    EQU     5
        ORG     100H
START:  LXI     D,MSG
        MVI     C,9
        CALL    BDOS
LOOP    DCR     C
        JNZ     LOOP
        RST     7
        RET
MSG:    DB      'Hi',0DH,0AH,'$'
"#,
                bytes: "11 0e 01 0e 09 cd 05 00 0d c2 08 01 ff c9 48 69 0d 0a 24",
            },
            Case {
                name: "an Intel macro and SET",
                reference: "AS 1.42 bld311",
                src: r#"LOAD    MACRO   REG,VAL
        MVI     REG,VAL
        ENDM
N       SET     1
        LOAD    A,N
N       SET     N+1
        LOAD    B,N
"#,
                bytes: "3e 01 06 02",
            },
        ],
    );
}

#[test]
fn a_first_column_word_is_a_label_unless_it_names_an_instruction() {
    // `done` without a colon is a label, as vasm has it, and `rts` in column
    // 0 is the instruction, as ca65 has it; so the source means the same as
    // the spelling both references read, whose bytes the cases above check.
    let bytes = |src: &str| {
        let asm = assemble("6502", src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        hex(&asm.section_bytes(SectionId(0)))
    };
    assert_eq!(
        bytes("done jmp done\nrts\n"),
        bytes("done:   jmp done\n        rts\n")
    );
    // `RES` is a Z80 instruction, so ca65's `res` is a directive only when
    // dotted. The bytes are GNU as's.
    let asm = assemble("z80", "        res 0,b\n");
    assert_eq!(hex(&asm.section_bytes(SectionId(0))), "cb 80");
}

#[test]
fn org_cannot_go_back_before_the_section_start() {
    let err = errors("z80", "        org 100h\n        nop\n        org 80h\n");
    assert!(
        err.contains("before the start of the section"),
        "got: {err}"
    );
}

#[test]
fn ca65_cpu_selection_switches_only_within_the_mos_family() {
    let asm = assemble(
        "6502",
        ".setcpu \"65C02\"\nstz $12\n.p02\nnop\n.pc02\nphx\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(hex(&asm.section_bytes(SectionId(0))), "64 12 ea da");
    errors("65c02", ".p02\nstz $12\n");
    errors("6502", ".setcpu \"Z80\"\n");
    errors("z80", ".pc02\n");
    let asm = assemble(
        "6502",
        ".p816\n.a16\nlda #$4321\n.setcpu \"65816\"\nlda #$21\n.setcpu \"hu6280\"\nlda $2012\n.p02\nlda $2012\n",
    );
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&asm.section_bytes(SectionId(0))),
        "a9 21 43 a9 21 a5 12 ad 12 20"
    );
}

#[test]
fn an_index_register_half_does_not_mix_with_h_l_or_memory() {
    for src in [
        "ld ixh,h",
        "ld l,iyl",
        "ld ixh,iyl",
        "ld ixh,(hl)",
        "ld (ix+1),ixl",
    ] {
        let err = errors("z80", &format!("        {src}\n"));
        assert!(err.contains("index register half"), "{src}: {err}");
    }
    assert!(errors("z80", "        rlc ixh\n").contains("invalid operands"));
    assert!(errors("z80", "        out (c),1\n").contains("takes a register or 0"));
}

/// Malformed 8-bit source must produce a diagnostic, never a panic. The
/// assertion is only that assembly terminated.
#[test]
fn malformed_8bit_input_never_panics() {
    let lines = [
        "*=",
        "* =",
        "*= $",
        "org",
        "org -1",
        "org label",
        "ORG 10H\nORG 10H",
        ".org",
        "equ",
        "x equ",
        "x defl",
        "x set",
        "x :=",
        ":= 1",
        ".segment",
        ".segment CODE",
        ".segment \"X\" :",
        ".setcpu",
        ".setcpu 6502",
        ".res",
        ".res ,",
        ".dbyt",
        ".lobytes",
        ".hibytes ,",
        ".asciiz 1",
        ".lobyte(",
        ".hibyte()",
        "lda #<",
        "lda >",
        "lda ^",
        "lda z:",
        "lda a:",
        // A branch target has no address size: ca65 and vasm both read the
        // prefix as a syntax error, since the operand is a place to go and
        // not an address to read.
        "bne z:$10",
        "bne a:$10",
        "beq zp:label",
        "lda z:,x",
        "lda (z:1),y",
        "lda $",
        "lda *",
        "lda **",
        "lda #$",
        "lda %",
        "lda %2",
        "lda $g",
        "af'",
        "ex af,af'",
        "ex af',af",
        "ld a,af'",
        "'",
        "''",
        "db '",
        "db ''''",
        "ld ixh",
        "ld ixh,",
        "ld ixh,ixh",
        "inc ixl,1",
        "in f",
        "in f,(b)",
        "in (c),a",
        "out (c),",
        "out (c),x",
        ".macro",
        ".endmacro",
        "m macro\n endm\n m 1,2",
        ".repeat",
        ".endrep",
        "if",
        "endif",
        "LOAD MACRO",
        "0FFH",
        "0B00H",
        "$FF",
        "%101",
        "lda 0ffh,z",
        "end",
        "db",
        "dw",
        "ds",
        "defs 1,",
    ];
    for archname in ["6502", "z80", "i8080"] {
        for line in lines {
            for src in [line.to_string(), format!("        {line}\n")] {
                let _ = assemble(archname, &src).section_bytes(SectionId(0));
            }
        }
    }
}

#[test]
fn ca65_segment_address_size_and_symbol_declarations() {
    for segment in [
        ".zeropage",
        ".segment \"ZEROPAGE\"",
        ".segment \"CUSTOM\": zeropage",
        ".segment \"CUSTOM\": ZP",
        ".segment \"CUSTOM\": Direct",
    ] {
        let src =
            format!("{segment}\nptr: .res 2\n.code\nalias=ptr+1\nlda ptr\nsta alias,x\nlda a:ptr");
        let asm = assemble("6502", &src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(
            hex(&asm.section_bytes(SectionId(0))),
            "a5 07 95 08 ad 07 00"
        );
    }
    for declaration in [".importzp", ".globalzp", ".exportzp"] {
        let src = format!(
            "{declaration} ptr,other\nlda ptr\nsta other\n.zeropage\nptr: .res 1\nother: .res 1"
        );
        let asm = assemble("6502", &src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(hex(&asm.section_bytes(SectionId(0))), "a5 04 85 05");
    }
    for src in [
        "lda ptr\n.zeropage\nptr: .res 1",
        ".segment \"zeropage\"\nptr: .res 1\n.code\nlda ptr",
    ] {
        let asm = assemble("6502", src);
        assert!(
            !asm.diags.has_errors(),
            "{}",
            asm.diags.render(&asm.sm, false)
        );
        assert_eq!(hex(&asm.section_bytes(SectionId(0))), "ad 03 00");
    }
    errors("6502", ".zeropage\nptr: .res 1\n.code\nlda ptr+256");
    errors("6502", ".zeropage\nptr: .res 1\n.code\nlda ptr\n.res 256");
}

#[test]
fn ca65_cheap_local_and_unnamed_labels() {
    check(
        "6502",
        &[
            Case {
                name: "cheap locals may be reused after the next global label",
                reference: "ca65",
                src: "main: ldx #3\n@loop: dex\n bne @loop\nother: ldx #1\n@loop: dex\n bne @loop",
                bytes: "a2 03 ca d0 fd a2 01 ca d0 fd",
            },
            Case {
                name: "forward cheap local",
                reference: "ca65",
                src: "main: bne @next\n@back: nop\n@next: dex\n bne @back",
                bytes: "d0 01 ea ca d0 fc",
            },
            Case {
                name: "non-local assignment reads the previous scope",
                reference: "ca65",
                src: "main: nop\n@loop: dex\nnext=@loop-main\n.byte next",
                bytes: "ea ca 01",
            },
            Case {
                name: "cheap local assignment keeps the same scope",
                reference: "ca65",
                src: "main: nop\n@value=5\n@tmp: ldy #@value\n bne @tmp",
                bytes: "ea a0 05 d0 fc",
            },
            Case {
                name: "relative references count matching unnamed labels",
                reference: "ca65",
                src: "main: bne :++\n: nop\n: nop\n bne :--\n beq :-+1",
                bytes: "d0 01 ea ea d0 fc f0 fc",
            },
            Case {
                name: "the current unnamed label is a backward reference",
                reference: "ca65",
                src: ": nop\n: nop\n: bne :---\n bne :-",
                bytes: "ea ea d0 fc d0 fc",
            },
            Case {
                name: "skipped definitions do not advance either counter",
                reference: "ca65",
                src: "main: bne :+\n@here: nop\n.if 0\n: nop\nfoo: nop\n.endif\n: bne @here",
                bytes: "d0 01 ea d0 fd",
            },
            Case {
                name: "repeated labels belong to the expansion",
                reference: "ca65",
                src: "main: bne :+\n.repeat 2\n: bne :-\n.endrepeat\n bne :--",
                bytes: "d0 00 d0 fe d0 fe d0 fa",
            },
            Case {
                name: "unnamed labels in data and selector expressions",
                reference: "ca65",
                src: "main: bne :+\n: .word :+, :-\n: .byte <:--",
                bytes: "d0 00 06 00 02 00 02",
            },
            Case {
                name: "each macro execution can define an unnamed label",
                reference: "ca65",
                src: "main: nop\n.macro step\n: dex\n bne :-\n.endmacro\n step\n step\n bne :--",
                bytes: "ea ca d0 fd ca d0 fd d0 f8",
            },
        ],
    );
}

#[test]
fn ca65_labels_have_local_visibility_and_require_definitions() {
    for src in [
        "main: nop\n@loop: dex\nnext=1\nbne @loop",
        "main: bne :+",
        "main: bne :--",
        "main: bne @missing",
        "@first: nop",
        "main: nop\n@: nop",
        "main: nop\n@loop: nop\n@loop: nop",
    ] {
        let report = errors("6502", src);
        assert!(!report.contains('\0'), "{report}");
    }
    errors("z80", "main: nop\n@loop: jr @loop");
    errors("z80", ": nop\n jr :-");
    for src in ["main: bne :+", "main: bne @missing"] {
        let mut asm = Assembler::new(
            arch::lookup("6502").unwrap(),
            Options::new().with_dialect(rsasm::lexer::Dialect::EightBit),
        );
        asm.assemble_str("missing.s", src);
        assert!(!asm.finish());
        let report = asm.diags.render(&asm.sm, false);
        assert!(report.contains("undefined local label"), "{report}");
    }
}

#[test]
fn intel_word_operators() {
    // Intel 8080/8085 Assembly Language Programming Manual, 9800301-04,
    // pp. 2-12 to 2-16. AS uses different expression spellings.
    for cpu in ["i8080", "i8085"] {
        check(
            cpu,
            &[
                Case {
                    name: "forward label, byte extraction, location and composition",
                    reference: "Intel",
                    src: r#"        ORG 1200H
        MVI A,HIGH target
        MVI B,LoW target
        LXI H,(HIGH target) SHL 8 OR low target
target: DB HIGH $, LOW $
flags   EQU NOT 0FFH
        MVI C,flags
        OUT -256
        ADI 0FFFFH
"#,
                    bytes: "3e 12 06 07 21 07 12 12 08 0e 00 d3 00 c6 ff",
                },
                Case {
                    name: "Intel precedence and 16-bit logical shifts",
                    reference: "Intel",
                    src: r#"        DB 1+2 SHL 3, 8 SHR 2 * 3, 1 OR 3 XOR 1, 15 XOR 7 AND 4
        DW NOT 1 EQ 2, NOT 2 EQ 2, NOT 0 AND 7
        DW -1 SHR 1, -1 MOD 10, 0FFFFH SHL 8, 1 SHL 16, -1 SHR 16
"#,
                    bytes: "11 06 02 0b ff ff 00 00 07 00 ff 7f 05 00 00 ff 00 00 00 00",
                },
                Case {
                    name: "Intel comparisons use magnitude and set all 16 bits",
                    reference: "Intel",
                    src: r#"        DW -1 GT 0, 0 LT -1, -1 EQ 0FFFFH, 1 LE 1, 2 GE 3, 1 NE 2
        DB (4=4), (4 EQ 4), NOT 0FFH
        IF (2 SHL 2) GE 8
        DB 19
        ENDIF
"#,
                    bytes: "ff ff ff ff ff ff ff ff 00 00 ff ff 01 ff 00 13",
                },
                Case {
                    name: "word operator spellings alone can still refer to symbols",
                    reference: "8bit",
                    src: "high EQU 3\nlow EQU 4\n DB high,low\n",
                    bytes: "03 04",
                },
            ],
        );
        for operand in ["-257", "256", "0FEFFH", "10000H", "1 SHL 8"] {
            errors(cpu, &format!(" MVI A,{operand}\n"));
            errors(cpu, &format!(" DB {operand}\n"));
        }
        assert!(errors(cpu, " DW 7 MOD 0\n").contains("remainder by zero"));
    }
}

#[test]
fn intel_words_are_scoped_to_the_intel_8bit_dialect() {
    errors("z80", " db 4 SHL 1\n");
    errors("6502", " .byte NOT 100\n");
    let mut asm = Assembler::new(
        arch::lookup("i8080").unwrap(),
        Options::new()
            .with_dialect(rsasm::lexer::Dialect::Gas)
            .with_relocatable(false),
    );
    asm.assemble_str("gas.s", " mvi a,HIGH 512\n");
    asm.finish();
    assert!(asm.diags.has_errors());
}

#[test]
fn ca65_lexical_scopes_and_procedures() {
    let programs = &[
        Case {
            name: "repeatable procedure labels and sizes",
            reference: "ca65 2.19 and ld65",
            src: r#"        jsr Read
        jsr Write
.proc Read
loop:   lda $2000
        bne loop
        rts
.endproc
.proc Write
loop:   sta $2000
        bne loop
        rts
.endproc
        .word Read::loop,Write::loop
        .byte .sizeof(Read),.sizeof(Write)
"#,
            bytes: "20 06 00 20 0c 00 ad 00 20 d0 fb 60 8d 00 20 d0 fb 60 06 00 0c 00 06 06",
        },
        Case {
            name: "nested namespaces, sibling and root selectors",
            reference: "ca65 2.19 and ld65",
            src: r#"value = 7
.scope io
value = 8
.scope read
port = 9
.endscope
.scope write
        .byte value,read::port,::value
.endscope
.endscope
        .byte io :: read :: port, ::io::value
"#,
            bytes: "08 09 07 09 08",
        },
        Case {
            name: "local forward shadowing and implicit parent lookup",
            reference: "ca65 2.19 and ld65",
            src: r#"color = $1234
.scope outer
.scope inner
        lda color,x
        .byte color
        .word next
color = $34
.endscope
next = $1234
.endscope
        lda color,x
"#,
            bytes: "bd 34 00 34 34 12 bd 34 12",
        },
        Case {
            name: "an outer name can set the addressing width",
            reference: "ca65 2.19 and ld65",
            src: r#"small = $20
.scope either
        lda small,x
small = $21
.endscope
.scope abs_only
        lda a:small,x
small = $1122
.endscope
"#,
            bytes: "b5 21 bd 22 11",
        },
        Case {
            name: "anonymous scopes, conditionals and cheap locals",
            reference: "ca65 2.19 and ld65",
            src: r#".if 0
.proc ignored
.endif
.scope
temp=3
        lda #temp
.endscope
.scope
temp=4
        lda #temp
.endscope
.proc Count
@again: dey
        bne @again
.endproc
"#,
            bytes: "a9 03 a9 04 88 d0 fd",
        },
        Case {
            name: "nearest previously declared scope wins",
            reference: "ca65 2.19 and ld65",
            src: r#".scope foo
bar=3
.endscope
.scope outer
        lda #foo::bar
.scope foo
bar=2
.endscope
        lda #foo::bar
        lda #::foo::bar
.endscope
"#,
            bytes: "a9 03 a9 02 a9 03",
        },
        Case {
            name: "qualified forward and external assignment",
            reference: "ca65 2.19 and ld65",
            src: r#".scope regs
        .word regs::code
.endscope
regs::code = $abcd
        .word regs::code
"#,
            bytes: "cd ab cd ab",
        },
        Case {
            name: "root jumps and nested procedure lengths",
            reference: "ca65 2.19 and ld65",
            src: r#"entry:  nop
.proc top
        jmp ::entry
.proc sub
        jsr ::entry
        rts
.endproc
        jsr sub
        .byte .sizeof(sub)
.endproc
        .byte .sizeof(top),.sizeof(top::sub)
"#,
            bytes: "ea 4c 00 00 20 00 00 60 20 04 00 04 0b 04",
        },
        Case {
            name: "outside references and parent procedures",
            reference: "ca65 2.19 and ld65",
            src: r#".proc outer
.proc inner
        jsr helper
        jsr outer
.endproc
helper: rts
.endproc
        .word outer,outer::inner,outer::helper
"#,
            bytes: "20 06 00 20 00 00 60 00 00 00 00 06 00",
        },
        Case {
            name: "nonlocal constants",
            reference: "ca65 2.19 and ld65",
            src: r#"base=$1234
.scope outer
        .word base
        .word ::base
        .ifdef base
        .byte 1
        .endif
.endscope
"#,
            bytes: "34 12 34 12",
        },
        Case {
            name: "read across scope before its definition",
            reference: "ca65 2.19 and ld65",
            src: r#".scope foo
        .byte bar
.endscope
foo::bar=5
"#,
            bytes: "05",
        },
        Case {
            name: "constant shadowing after earlier use",
            reference: "ca65 2.19 and ld65",
            src: r#"val = 3
.scope outer
        .byte val
val = 4
        .byte val
.endscope
"#,
            bytes: "04 04",
        },
    ];
    for cpu in ["6502", "65c02", "65816", "45gs02"] {
        check(cpu, programs);
    }
}

#[test]
fn ca65_scopes_validate_paths_and_nesting() {
    for (src, message) in [
        (".proc\n", "expected a name"),
        (".proc Foo\n.endscope\n", "no open `.scope`"),
        (".scope Foo\n.endproc\n", "no open `.proc`"),
        (".proc missing\n", "unclosed `.proc`"),
        (".scope\n", "unclosed `.scope`"),
        (".scope Foo\n.endscope extra\n", "unexpected tokens"),
        (
            ".scope Foo\n.endscope\n.proc Foo\n.endproc\n",
            "duplicate scope",
        ),
        (".scope Foo\nn=1\nn=2\n.endscope\n", "already defined"),
        (
            ".word future::target\n.scope future\ntarget: nop\n.endscope\n",
            "no such scope",
        ),
        (
            ".scope Foo\nn=3\n.endscope\n.byte .sizeof(Foo)\n",
            "size of",
        ),
        (".scope Foo\nn=3\n.endscope\n.byte n\n", "undefined"),
        (".scope Foo:far\n.endscope\n", "invalid scope address size"),
        (
            ".scope Foo\n.scope child\nv=3\n.endscope\n.endscope\n.scope outer\n.scope Foo\n.endscope\n.byte Foo::child::v\n.endscope\n",
            "no such scope",
        ),
        (
            "small=$20\n.scope Foo\n lda small,x\nsmall=$1234\n.endscope\n",
            "out of range",
        ),
    ] {
        let err = errors("6502", src);
        assert!(err.contains(message), "{src}: {err}");
    }
    errors("z80", ".scope Foo\n.endscope\n");
}
