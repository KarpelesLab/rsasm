//! Encoding tests for the Intel 8051 and 8052 (MCS-51) backend.
//!
//! Every expected image here was produced by the Macro Assembler AS (`asl
//! -cpu 8051` or `-cpu 8052` with `p2bin`, after its own `stddef51.inc`), or where a case
//! says so by SDCC's sdas8051 with sdld, from the same source, the way
//! `tools/xas-diff/run.sh` runs them. ASM51 address checks are rsasm's own.
//! The paired programs use direct addresses or EQU for ASM51 constructs
//! that AS does not support.
//! The corpora there are the full check; these keep the rules that are
//! easiest to break in the hermetic suite.

#![cfg(feature = "retro")]

mod common;

use common::hex;
use rsasm::arch;
use rsasm::arch::retro::mcs51;
use rsasm::assembler::{Assembler, Options};
use rsasm::section::SectionId;
use std::collections::BTreeMap;

/// Assembles `src` the way `rsasm -a 8051 -f bin` does.
fn assemble(src: &str) -> Assembler {
    assemble_for("8051", src)
}

fn assemble_for(cpu: &str, src: &str) -> Assembler {
    let a = arch::lookup(cpu).expect("backend is compiled in");
    let options = Options::new()
        .with_dialect(a.default_dialect())
        .with_relocatable(false);
    let mut asm = Assembler::new(a, options);
    asm.assemble_str("test.s", src);
    asm.finish();
    asm
}

#[track_caller]
fn image(src: &str) -> String {
    image_for("8051", src)
}

#[track_caller]
fn image_for(cpu: &str, src: &str) -> String {
    let asm = assemble_for(cpu, src);
    assert!(
        !asm.diags.has_errors(),
        "{src}\n{}",
        asm.diags.render(&asm.sm, false)
    );
    hex(&asm.section_bytes(SectionId(0)))
}

#[track_caller]
fn check(src: &str, want: &str) {
    let got = image(src);
    assert_eq!(got, want, "\n{src}\n  want: {want}\n   got: {got}");
}

#[track_caller]
fn refused(src: &str, message: &str) {
    let asm = assemble(src);
    let text = asm.diags.render(&asm.sm, false);
    assert!(asm.diags.has_errors(), "not refused:\n{src}");
    assert!(
        text.contains(message),
        "\n{src}\n  want an error containing: {message}\n  got: {text}"
    );
}

/// One source line for each of the 255 opcodes, with the bytes AS gives it:
/// the first line of `tools/xas-diff/i8051.txt` that produces each opcode.
const OPCODES: &[(&str, &str)] = &[
    ("nop", "00"),
    ("ajmp 0H", "01 00"),
    ("ljmp 0H", "02 00 00"),
    ("rr A", "03"),
    ("inc A", "04"),
    ("inc 0H", "05 00"),
    ("inc @R0", "06"),
    ("inc @R1", "07"),
    ("inc R0", "08"),
    ("inc R1", "09"),
    ("inc R2", "0a"),
    ("inc R3", "0b"),
    ("inc R4", "0c"),
    ("inc R5", "0d"),
    ("inc R6", "0e"),
    ("inc R7", "0f"),
    ("jbc 0H,$", "10 00 fd"),
    ("acall 0H", "11 00"),
    ("lcall 0H", "12 00 00"),
    ("rrc A", "13"),
    ("dec A", "14"),
    ("dec 0H", "15 00"),
    ("dec @R0", "16"),
    ("dec @R1", "17"),
    ("dec R0", "18"),
    ("dec R1", "19"),
    ("dec R2", "1a"),
    ("dec R3", "1b"),
    ("dec R4", "1c"),
    ("dec R5", "1d"),
    ("dec R6", "1e"),
    ("dec R7", "1f"),
    ("jb 0H,$", "20 00 fd"),
    ("ajmp 1FFH", "21 ff"),
    ("ret", "22"),
    ("rl A", "23"),
    ("add A,#0H", "24 00"),
    ("add A,0H", "25 00"),
    ("add A,@R0", "26"),
    ("add A,@R1", "27"),
    ("add A,R0", "28"),
    ("add A,R1", "29"),
    ("add A,R2", "2a"),
    ("add A,R3", "2b"),
    ("add A,R4", "2c"),
    ("add A,R5", "2d"),
    ("add A,R6", "2e"),
    ("add A,R7", "2f"),
    ("jnb 0H,$", "30 00 fd"),
    ("acall 1FFH", "31 ff"),
    ("reti", "32"),
    ("rlc A", "33"),
    ("addc A,#0H", "34 00"),
    ("addc A,0H", "35 00"),
    ("addc A,@R0", "36"),
    ("addc A,@R1", "37"),
    ("addc A,R0", "38"),
    ("addc A,R1", "39"),
    ("addc A,R2", "3a"),
    ("addc A,R3", "3b"),
    ("addc A,R4", "3c"),
    ("addc A,R5", "3d"),
    ("addc A,R6", "3e"),
    ("addc A,R7", "3f"),
    ("jc $", "40 fe"),
    ("ajmp 2AAH", "41 aa"),
    ("orl 0H,A", "42 00"),
    ("orl 0H,#0H", "43 00 00"),
    ("orl A,#0H", "44 00"),
    ("orl A,0H", "45 00"),
    ("orl A,@R0", "46"),
    ("orl A,@R1", "47"),
    ("orl A,R0", "48"),
    ("orl A,R1", "49"),
    ("orl A,R2", "4a"),
    ("orl A,R3", "4b"),
    ("orl A,R4", "4c"),
    ("orl A,R5", "4d"),
    ("orl A,R6", "4e"),
    ("orl A,R7", "4f"),
    ("jnc $", "50 fe"),
    ("acall 2AAH", "51 aa"),
    ("anl 0H,A", "52 00"),
    ("anl 0H,#0H", "53 00 00"),
    ("anl A,#0H", "54 00"),
    ("anl A,0H", "55 00"),
    ("anl A,@R0", "56"),
    ("anl A,@R1", "57"),
    ("anl A,R0", "58"),
    ("anl A,R1", "59"),
    ("anl A,R2", "5a"),
    ("anl A,R3", "5b"),
    ("anl A,R4", "5c"),
    ("anl A,R5", "5d"),
    ("anl A,R6", "5e"),
    ("anl A,R7", "5f"),
    ("jz $", "60 fe"),
    ("ajmp 355H", "61 55"),
    ("xrl 0H,A", "62 00"),
    ("xrl 0H,#0H", "63 00 00"),
    ("xrl A,#0H", "64 00"),
    ("xrl A,0H", "65 00"),
    ("xrl A,@R0", "66"),
    ("xrl A,@R1", "67"),
    ("xrl A,R0", "68"),
    ("xrl A,R1", "69"),
    ("xrl A,R2", "6a"),
    ("xrl A,R3", "6b"),
    ("xrl A,R4", "6c"),
    ("xrl A,R5", "6d"),
    ("xrl A,R6", "6e"),
    ("xrl A,R7", "6f"),
    ("jnz $", "70 fe"),
    ("acall 355H", "71 55"),
    ("orl C,0H", "72 00"),
    ("jmp @A+DPTR", "73"),
    ("mov A,#0H", "74 00"),
    ("mov 0H,#0H", "75 00 00"),
    ("mov @R0,#0H", "76 00"),
    ("mov @R1,#0H", "77 00"),
    ("mov R0,#0H", "78 00"),
    ("mov R1,#0H", "79 00"),
    ("mov R2,#0H", "7a 00"),
    ("mov R3,#0H", "7b 00"),
    ("mov R4,#0H", "7c 00"),
    ("mov R5,#0H", "7d 00"),
    ("mov R6,#0H", "7e 00"),
    ("mov R7,#0H", "7f 00"),
    ("sjmp $", "80 fe"),
    ("ajmp 400H", "81 00"),
    ("anl C,0H", "82 00"),
    ("movc A,@A+PC", "83"),
    ("div AB", "84"),
    ("mov 0H,0H", "85 00 00"),
    ("mov 0H,@R0", "86 00"),
    ("mov 0H,@R1", "87 00"),
    ("mov 0H,R0", "88 00"),
    ("mov 0H,R1", "89 00"),
    ("mov 0H,R2", "8a 00"),
    ("mov 0H,R3", "8b 00"),
    ("mov 0H,R4", "8c 00"),
    ("mov 0H,R5", "8d 00"),
    ("mov 0H,R6", "8e 00"),
    ("mov 0H,R7", "8f 00"),
    ("mov DPTR,#0H", "90 00 00"),
    ("acall 400H", "91 00"),
    ("mov 0H,C", "92 00"),
    ("movc A,@A+DPTR", "93"),
    ("subb A,#0H", "94 00"),
    ("subb A,0H", "95 00"),
    ("subb A,@R0", "96"),
    ("subb A,@R1", "97"),
    ("subb A,R0", "98"),
    ("subb A,R1", "99"),
    ("subb A,R2", "9a"),
    ("subb A,R3", "9b"),
    ("subb A,R4", "9c"),
    ("subb A,R5", "9d"),
    ("subb A,R6", "9e"),
    ("subb A,R7", "9f"),
    ("orl C,/0H", "a0 00"),
    ("ajmp 5FFH", "a1 ff"),
    ("mov C,0H", "a2 00"),
    ("inc DPTR", "a3"),
    ("mul AB", "a4"),
    ("mov @R0,0H", "a6 00"),
    ("mov @R1,0H", "a7 00"),
    ("mov R0,0H", "a8 00"),
    ("mov R1,0H", "a9 00"),
    ("mov R2,0H", "aa 00"),
    ("mov R3,0H", "ab 00"),
    ("mov R4,0H", "ac 00"),
    ("mov R5,0H", "ad 00"),
    ("mov R6,0H", "ae 00"),
    ("mov R7,0H", "af 00"),
    ("anl C,/0H", "b0 00"),
    ("acall 5FFH", "b1 ff"),
    ("cpl 0H", "b2 00"),
    ("cpl C", "b3"),
    ("cjne A,#0H,$", "b4 00 fd"),
    ("cjne A,0H,$", "b5 00 fd"),
    ("cjne @R0,#0H,$", "b6 00 fd"),
    ("cjne @R1,#0H,$", "b7 00 fd"),
    ("cjne R0,#0H,$", "b8 00 fd"),
    ("cjne R1,#0H,$", "b9 00 fd"),
    ("cjne R2,#0H,$", "ba 00 fd"),
    ("cjne R3,#0H,$", "bb 00 fd"),
    ("cjne R4,#0H,$", "bc 00 fd"),
    ("cjne R5,#0H,$", "bd 00 fd"),
    ("cjne R6,#0H,$", "be 00 fd"),
    ("cjne R7,#0H,$", "bf 00 fd"),
    ("push 0H", "c0 00"),
    ("ajmp 6C3H", "c1 c3"),
    ("clr 0H", "c2 00"),
    ("clr C", "c3"),
    ("swap A", "c4"),
    ("xch A,0H", "c5 00"),
    ("xch A,@R0", "c6"),
    ("xch A,@R1", "c7"),
    ("xch A,R0", "c8"),
    ("xch A,R1", "c9"),
    ("xch A,R2", "ca"),
    ("xch A,R3", "cb"),
    ("xch A,R4", "cc"),
    ("xch A,R5", "cd"),
    ("xch A,R6", "ce"),
    ("xch A,R7", "cf"),
    ("pop 0H", "d0 00"),
    ("acall 6C3H", "d1 c3"),
    ("setb 0H", "d2 00"),
    ("setb C", "d3"),
    ("da A", "d4"),
    ("djnz 0H,$", "d5 00 fd"),
    ("xchd A,@R0", "d6"),
    ("xchd A,@R1", "d7"),
    ("djnz R0,$", "d8 fe"),
    ("djnz R1,$", "d9 fe"),
    ("djnz R2,$", "da fe"),
    ("djnz R3,$", "db fe"),
    ("djnz R4,$", "dc fe"),
    ("djnz R5,$", "dd fe"),
    ("djnz R6,$", "de fe"),
    ("djnz R7,$", "df fe"),
    ("movx A,@DPTR", "e0"),
    ("ajmp 7FFH", "e1 ff"),
    ("movx A,@R0", "e2"),
    ("movx A,@R1", "e3"),
    ("clr A", "e4"),
    ("mov A,0H", "e5 00"),
    ("mov A,@R0", "e6"),
    ("mov A,@R1", "e7"),
    ("mov A,R0", "e8"),
    ("mov A,R1", "e9"),
    ("mov A,R2", "ea"),
    ("mov A,R3", "eb"),
    ("mov A,R4", "ec"),
    ("mov A,R5", "ed"),
    ("mov A,R6", "ee"),
    ("mov A,R7", "ef"),
    ("movx @DPTR,A", "f0"),
    ("acall 7FFH", "f1 ff"),
    ("movx @R0,A", "f2"),
    ("movx @R1,A", "f3"),
    ("cpl A", "f4"),
    ("mov 0H,A", "f5 00"),
    ("mov @R0,A", "f6"),
    ("mov @R1,A", "f7"),
    ("mov R0,A", "f8"),
    ("mov R1,A", "f9"),
    ("mov R2,A", "fa"),
    ("mov R3,A", "fb"),
    ("mov R4,A", "fc"),
    ("mov R5,A", "fd"),
    ("mov R6,A", "fe"),
    ("mov R7,A", "ff"),
];

#[test]
fn every_opcode_assembles_as_as_assembles_it() {
    for (src, want) in OPCODES {
        for cpu in ["8051", "8052"] {
            let got = image_for(cpu, &format!("\t{src}\n"));
            assert_eq!(got, *want, "{cpu} {src}");
        }
    }
}

#[test]
fn the_instruction_set_is_exactly_255_opcodes() {
    let mut seen: BTreeMap<u8, Vec<&str>> = BTreeMap::new();
    mcs51::for_each_opcode(|m, _, op| seen.entry(op).or_default().push(m));
    let duplicated: Vec<_> = seen.iter().filter(|(_, v)| v.len() > 1).collect();
    assert!(duplicated.is_empty(), "listed twice: {duplicated:02x?}");
    assert_eq!(seen.len(), 255);
    assert!(!seen.contains_key(&0xa5), "A5H is the one undefined opcode");
    // And the table agrees with what the corpus line for each opcode gives.
    let from_corpus: Vec<u8> = OPCODES
        .iter()
        .map(|(_, b)| u8::from_str_radix(&b[..2], 16).unwrap())
        .collect();
    assert_eq!(from_corpus, seen.keys().copied().collect::<Vec<_>>());
    for (src, _) in OPCODES {
        let m = src.split_whitespace().next().unwrap();
        assert!(mcs51::is_mnemonic(m), "{m}");
    }
}

#[test]
fn operand_bytes_follow_the_opcode() {
    // `MOV direct,direct` carries its source first.
    check("\tMOV 30H,31H\n\tMOV ACC,ACC\n", "85 31 30 85 e0 e0");
    // 16-bit fields are high byte first; `DW` is low byte first.
    check("\tLJMP 1234H\n\tMOV DPTR,#1234H\n", "02 12 34 90 12 34");
    check(
        "\tDW 1234H\n\tDB 'AB',0\n\tDW $,LBL\nLBL:\tNOP\n",
        "34 12 41 42 00 05 00 09 00 00",
    );
    check(
        "\tLCALL -1\n\tMOV DPTR,#-1\n\tMOV A,#-128\n",
        "12 ff ff 90 ff ff 74 80",
    );
}

#[test]
fn register_and_bit_names_are_predefined_in_either_case() {
    check("\tMOV A,acc\n\tmov b,A\n\tSETB tr0\n", "e5 e0 f5 f0 d2 8c");
}

#[test]
fn bits_are_written_as_byte_dot_bit() {
    check(
        "\tMOV C,P1.3\n\tMOV ACC.7,C\n\tANL C,/B.0\n\tORL C,PSW.1\n\tCPL 20H.0\n\tCLR 2FH.7\n",
        "a2 93 92 e7 b0 f0 72 d1 b2 00 c2 7f",
    );
    // The `.` splits the whole operand, as AS splits it at its last `.`.
    check("\tSETB 20H+1.3\n\tCPL P1.1+2\n", "d2 0b b2 93");
}

#[test]
fn bit_symbols_are_defined_with_bit() {
    check(
        "FLAG BIT 21H.7\nLED BIT P1.3\n\tSETB FLAG\n\tCLR LED\n\tJB FLAG,$\n",
        "d2 0f c2 93 20 0f fd",
    );
    check("\tSETB LATER\nLATER BIT TCON.6\n", "d2 8e");
}

#[test]
fn asm51_typed_addresses_and_immediates() {
    // AS takes the corresponding numeric EQU values for these ASM51 names.
    check(
        "Counter DATA 30H\nStack IDATA 60H\nBuffer XDATA 8000H\nEntry CODE 0100H\n MOV Counter,#0\n MOV SP,#Stack-1\n MOV DPTR,#Buffer\n MOVX A,@DPTR\n LJMP Entry\n",
        "75 30 00 75 81 5f 90 80 00 e0 02 01 00",
    );
    check(
        "Foo DATA 22H\nBar DATA 25H\n MOV A,Bar-Foo\n MOV A,Foo+2\n MOV A,1+Bar\n SETB Bar.1\n",
        "e5 03 e5 24 e5 26 d2 29",
    );
    check(
        "port DATA 32H\nvalue EQU port\n MOV A,value\nvalue SET 5\n MOV A,value\n",
        "e5 32 e5 05",
    );
    check(
        "Later CODE target\n LJMP Later\ntarget: ret\n",
        "02 00 03 22",
    );
    check(
        "Ram SFRB 2FH\nPort SFRB 0F8H\n SETB Ram.7\n SETB Port.7\n",
        "d2 7f d2 ff",
    );
}

#[test]
fn asm51_checks_address_declarations_even_without_uses() {
    for (kind, largest) in [
        ("DATA", 255),
        ("IDATA", 255),
        ("BIT", 255),
        ("SFR", 255),
        ("XDATA", 65535),
        ("CODE", 65535),
    ] {
        check(&format!("item {kind} {largest}\n NOP\n"), "00");
        for n in [-1, largest + 1] {
            refused(&format!("item {kind} {n}\n"), "out of range");
        }
    }
    for address in ["1FH", "30H", "81H", "0FFH"] {
        refused(&format!("item SFRB {address}\n"), "not bit addressable");
    }
    refused("item BIT P1.8\n", "bit number");
    refused("item CODE missing\n", "undefined symbol");
    refused("item DATA 2\nitem DATA 3\n", "already defined");
    refused("base XDATA 20H\nitem DATA base\n", "found XDATA");
    refused("item BIT base.1\nbase IDATA 20H\n", "requires a DATA byte");
}

#[test]
fn asm51_operands_check_aliases_and_forward_references() {
    // ABI- and space-specific rejections are rsasm's own checks.
    for op in [
        "MOV A,item",
        "MOV item,#3",
        "MOV 30H,item",
        "MOV item,30H",
        "INC item",
        "DJNZ item,$",
        "CJNE A,item,$",
        "ORL A,item",
        "PUSH item",
    ] {
        refused(&format!(" {op}\nitem BIT 20H\n"), "expected a DATA address");
    }
    for op in [
        "SETB item",
        "CLR item",
        "CPL item",
        "MOV item,C",
        "MOV C,item",
        "ANL C,/item",
        "ORL C,item",
        "JB item,$",
        "JBC item,$",
    ] {
        refused(&format!("item DATA 20H\n {op}\n"), "expected a BIT address");
    }
    for op in [
        "SJMP item",
        "JNZ item",
        "JNB P1.0,item",
        "AJMP item",
        "LJMP item",
        "ACALL item",
        "LCALL item",
        "JMP item",
        "CALL item",
        "DJNZ R0,item",
        "CJNE A,#1,item",
    ] {
        refused(
            &format!(" {op}\nitem XDATA 20H\n"),
            "expected a CODE address",
        );
    }
    for src in [
        " MOV A,Alias\nAlias EQU Flag+1\nFlag BIT 2\n",
        "Flag BIT 20H\nAlias EQU Flag\n MOV A,Alias\nAlias SET 5\n",
        " MOV A,TR0\n",
        " MOV A,ACC.0\n",
        " MOV A,here\nhere: nop\n",
        "buf IDATA 32H\n MOV A,buf\n",
    ] {
        refused(src, "expected a DATA address");
    }
    refused(" SETB P1\n", "expected a BIT address");
    refused(" SETB port.2\nport XDATA 20H\n", "requires a DATA byte");
    refused(" MOV A,P1+P2\n", "cannot add two");
    refused(" MOV A,P1-TR0\n", "different MCS-51 spaces");
}

#[test]
fn asm51_bit_numbers_accept_named_constants_and_expressions() {
    check(
        "n EQU 2\nflag BIT 20H.n+1\n SETB P1.n\n CLR (20H+1).n\n SETB flag\n",
        "d2 92 c2 0a d2 03",
    );
    check(
        " SETB P1 .pin\n SETB P1. pin\n SETB P1 . pin\npin EQU 3\n",
        "d2 93 d2 93 d2 93",
    );
    refused("n EQU 8\n SETB P1.n\n", "a bit number must be 0 to 7");
    refused(
        "index DATA 2\n SETB P1.index\n",
        "a bit number must be an absolute number",
    );
}

#[test]
fn asm51_bit_selectors_check_the_byte_even_outside_bit_instructions() {
    for src in [
        "buf XDATA 20H\n MOV A,#buf.3\n",
        " DB buf.3\nbuf IDATA 20H\n",
        "buf XDATA 20H\nnumber EQU buf.3\n DB number\n",
        "buf XDATA 20H\n BSEG AT buf.3\n DBIT 1\n",
    ] {
        refused(src, "a bit selector requires a DATA byte");
    }
    refused(
        "num DATA 1\n SETB P1.(num)\n",
        "a bit number must be an absolute number",
    );
    check(
        "port DATA 20H\n DB port.3,21H.4\n MOV A,#P1.2\n",
        "03 0c 74 92",
    );
}

#[test]
fn cy_is_the_carry_where_c_could_stand() {
    check(
        "\tCLR CY\n\tSETB CY\n\tCPL CY\n\tMOV CY,21H.0\n\tMOV 21H.1,CY\n\tANL CY,/CY\n\tJNB CY,$\n",
        "c3 d3 b3 a2 08 92 09 b0 d7 30 d7 fd",
    );
}

#[test]
fn using_selects_the_bank_the_ar_names_refer_to() {
    check(
        "\tUSING 2\n\tPUSH AR1\n\tPOP AR6\n\tMOV A,AR7\n",
        "c0 11 d0 16 e5 17",
    );
    check(
        "USING Bank3\nPUSH AR1\nusing bank0\nPOP ar1\nUSING BANK1+1\nMOV A,AR4\n",
        "c0 19 d0 01 e5 14",
    );
    for n in ["-1", "4", "256"] {
        refused(&format!(" USING {n}\n"), "register bank from 0 to 3");
    }
}

#[test]
fn asm51_module_controls_select_the_device_names() {
    // ASM51 syntax. AS takes these names from its stddef51.inc header.
    check("$MOD51\n MOV A,P1\n SETB TR1\n", "e5 90 d2 8e");
    check(
        "$nomod51\n IFDEF P1\n DB 1\n ELSE\n DB 2\n ENDIF\nP1 DATA 20H\nCY BIT 7\n SETB P1.2\n SETB CY\n SETB C\n USING 2\n MOV A,AR1\n",
        "02 d2 02 d2 07 d3 e5 11",
    );
    check(" IF 0\n$NOMOD51\n ENDIF\n MOV A,P1\n", "e5 90");
    for cpu in ["8051", "8052"] {
        for op in [
            "MOV A,P1",
            "MOV A,p1",
            "SETB RI",
            "CLR CY",
            ".arch 8052\n SETB TR2",
        ] {
            let asm = assemble_for(cpu, &format!("$NOMOD51\n {op}\n"));
            assert!(asm.diags.has_errors(), "{cpu}: {op}");
        }
    }
    refused("$MOD51\n$NOMOD51\n", "duplicate ASM51 module control");
    refused("$NOMOD51 foo\n", "unexpected operand");
    refused(" NOP\n$NOMOD51\n", "must precede the program");
}

#[test]
fn asm51_absolute_segments_emit_only_code() {
    let src = r#"DSEG AT 30H
Count:  DS 1
Name    DS 3
ISEG AT 80H
Stack   DS 10
XSEG AT 1234H
Buffer  DS 200
BSEG AT 3
Flag    DBIT 1
Ready:  DBIT 1
CSEG AT 40H
        MOV Count,#0
        MOV R0,#Stack
        MOV DPTR,#Buffer
        SETB Flag
        CLR Ready
        MOV A,Name
        SJMP $
"#;
    // AS produces the same image using EQU for the RAM labels.
    for cpu in ["8051", "8052"] {
        assert_eq!(
            image_for(cpu, src),
            "75 30 00 78 80 90 12 34 d2 03 c2 04 e5 31 80 fe"
        );
        let asm = assemble_for(cpu, src);
        assert_eq!(
            rsasm::output::ihex::build(&asm).unwrap(),
            b":100040007530007880901234D203C204E53180FE0E\n:00000001FF\n"
        );
    }
}

#[test]
fn asm51_segments_resume_their_own_counter() {
    check(
        r#"dseg at 30h
item    ds 2
iseg at 60h
stack   ds 1
xseg at 8000h
buf     ds 4
bseg at 1
flag    dbit 1
cseg at 100h
start:  nop
dseg
nxt:    ds 3
iseg
nxti:   ds 1
xseg
nxtx:   ds 2
bseg
nxtb:   dbit 2
cseg
        db item,nxt,stack,nxti,flag,nxtb
        dw buf,nxtx,start,$
"#,
        "00 30 32 60 61 01 02 00 80 04 80 00 01 0d 01",
    );
    check(
        "CSEG AT 40H\n SJMP next\nDSEG AT 30H\nval: DS 1\nCSEG AT 45H\nnext: MOV A,val\n",
        "80 03 00 00 00 e5 30",
    );
    check(
        "CSEG AT 1234H\n MOV A,val\nDSEG AT 22H\nval: DS 2\n",
        "e5 22",
    );
}

#[test]
fn asm51_implicit_code_origins_check_the_address_space_and_final_size() {
    refused(" ORG 10000H\n NOP\n", "CODE origin is out of range");
    refused(" ORG 0FFFFH\n DW 1\n", "64 KiB code space");
    refused(" DS 65537\n", "64 KiB code space");
    refused("buf XDATA 20H\n ORG buf\n NOP\n", "found XDATA");
    refused(" NOP\n ORG $-1\n", "cannot move backwards");
    // The location follows the final length of the generic JMP.
    check(
        " ORG 0100H\n JMP next\n ORG $+5\nnext: SJMP $\n",
        "80 05 00 00 00 00 00 80 fe",
    );
}

#[test]
fn asm51_ram_locations_follow_executed_statements() {
    check(
        "DSEG AT 30H\nFirst: DS 2*3\nHere EQU $\nLen EQU $-First\nORG $+2\nLast: DS 1\nCSEG\n MOV A,First\n MOV A,Here\n MOV A,Last\n MOV A,#Len\n",
        "e5 30 e5 36 e5 38 74 06",
    );
    check(
        r#"DSEG AT 20H
EACH    MACRO COUNT
        DS COUNT
        ENDM
first:  EACH 3
        IF 0
        DS 200H
        ELSEIF $==23H
        .repeat 2
        DS 1
        .endrepeat
        ENDIF
second: EACH 4
CSEG
        DB first,second
        SETB second.1
"#,
        "20 25 d2 29",
    );
    check(
        "DSEG AT 0FFH\nLast DS 1\nLen EQU $-Last\nCSEG\n DB Len\n",
        "01",
    );
    check("BSEG AT 0FFH\nFlag DBIT 1\nCSEG\n SETB Flag\n", "d2 ff");
    check("CSEG AT 0FFFFH\n NOP\n", "00");
}

#[test]
fn asm51_checks_segment_origins_allocations_and_uses() {
    for (src, message) in [
        ("DSEG 20H", "expected AT"),
        ("CSEG AT", "absolute segment address"),
        ("ISEG AT -1", "origin is out of range"),
        ("XSEG AT 10000H", "origin is out of range"),
        ("BSEG\n ORG 100H", "origin is out of range"),
        ("CSEG AT 0FFFFH\n DB 1,2", "64 KiB code space"),
        ("DSEG\n DS -1", "cannot be negative"),
        ("ISEG AT 0FFH\n DS 2", "reservation exceeds"),
        ("XSEG AT 0FFFFH\n DS 2", "reservation exceeds"),
        ("BSEG AT 0FFH\n DBIT 2", "reservation exceeds"),
        ("DSEG\n DS 256\npast:", "label is out of range"),
        ("DSEG\n DS later\nlater EQU 3", "absolute value"),
        ("BSEG\n DS 1", "use DBIT"),
        ("DSEG\n DBIT 1", "DBIT requires BSEG"),
        ("CSEG\n DBIT 1", "DBIT requires BSEG"),
        ("DSEG\n NOP", "switch to CSEG"),
        ("XSEG\n DB 1,2", "switch to CSEG"),
        ("BSEG\nflag DBIT 1\nCSEG\n MOV A,flag", "found BIT"),
        ("ISEG\nvar DS 1\nCSEG\n MOV A,var", "found IDATA"),
        ("DSEG\nvar DS 1\nCSEG\n LJMP var", "found DATA"),
        ("XSEG\nvar DS 1\nDSEG AT var", "found XDATA"),
        ("CSEG\n SETB var\nDSEG\nvar DS 1", "found DATA"),
    ] {
        refused(&format!("{src}\n"), message);
    }
}

#[test]
fn generic_jumps_take_the_form_that_reaches() {
    check(
        "\tORG 7F0H\n\tJMP 810H\n\tCALL 810H\n\tJMP 900H\n\tCALL 7F0H\n",
        "80 1e 12 08 10 02 09 00 f1 f0",
    );
    // The jump grows, which moves the call after it to 7FDH, where the
    // block after it still holds its target.
    let zeros = |n: usize| vec!["00"; n].join(" ");
    check(
        "\tORG 7C0H\n\tJMP FAR\n\tDS 3AH\n\tCALL NEAR\nNEAR:\tRET\n\tORG 1000H\nFAR:\tRET\n",
        &format!("02 10 00 {} f1 ff 22 {} 22", zeros(0x3a), zeros(0x800)),
    );
    check("\tORG 0FFF0H\n\tJMP 0\n", "02 00 00");
}

#[test]
fn relative_branches_reach_127_forward_and_128_back() {
    check(
        "\tORG 100H\n\tSJMP $+129\n\tSJMP $-126\n\tCJNE R3,#0,$-125\n\tDJNZ 30H,$+130\n",
        "80 7f 80 80 bb 00 80 d5 30 7f",
    );
}

#[test]
fn an_ajmp_takes_its_block_from_the_address_after_it() {
    // rsasm's own rule, the CPU's: the same bytes AS gives the generic `JMP`
    // and `CALL` here. AS and sdas8051 refuse the `AJMP` and `ACALL`.
    check("\tORG 7FEH\n\tAJMP 0FF0H\n", "e1 f0");
    check("\tORG 7FEH\n\tACALL 0FF0H\n", "f1 f0");
    // ...and refuse a target in the block being left, which they assemble.
    refused("\tORG 7FEH\n\tAJMP 7F0H\n", "outside the 2 KB region");
    refused("\tORG 7FFH\n\tACALL 0\n", "outside the 2 KB region");
}

#[test]
fn a_label_may_take_a_predefined_name() {
    // From sdas8051, which predefines the upper-case names only.
    check(
        "\tORG 0\n\tSJMP p1\n\tMOV A,P1\np1:\tSETB RI\nri:\tSJMP ri\n",
        "80 02 e5 90 d2 98 80 fe",
    );
}

#[test]
fn what_as_refuses_is_refused() {
    refused("\tORG 900H\n\tAJMP 0\n", "outside the 2 KB region");
    refused("\tORG 900H\n\tACALL 100H\n", "outside the 2 KB region");
    refused("\tSJMP $+130\n", "out of range");
    refused("\tORG 100H\n\tCJNE A,#1,$-126\n", "out of range");
    refused("\tSJMP $-5\n", "outside the 64 KB region");
    refused("\tJMP $-5\n", "outside the 64 KB region");
    refused("\tCALL -1\n", "outside the 64 KB region");
    refused("\tJMP 12345H\n", "outside the 64 KB region");
    refused("\tMOV A,#256\n", "out of range");
    refused("\tMOV A,#-129\n", "out of range");
    refused("\tMOV A,-1\n", "out of range");
    refused("\tMOV A,256\n", "out of range");
    refused("\tJB 100H,$\n", "out of range");
    refused("\tLJMP 10000H\n", "out of range");
    refused("\tMOV DPTR,#10000H\n", "out of range");
    refused("\tSETB P1.8\n", "a bit number must be 0 to 7");
    refused("\tMOV A,C\n", "invalid operands for `mov`");
    refused("\tMOV CY,A\n", "invalid operands for `mov`");
    refused("\tMOV A,CY\n", "invalid operands for `mov`");
    refused("\tXRL C,20H\n", "invalid operands for `xrl`");
    refused("\tDEC DPTR\n", "invalid operands for `dec`");
    refused("\tMUL A\n", "invalid operands for `mul`");
    refused("\tPUSH A\n", "invalid operands for `push`");
    refused("\tCPL DPTR\n", "invalid operands for `cpl`");
    refused("\tMOV A,@R2\n", "expected `@R0`");
    refused("\tMOVX A,@A+DPTR\n", "invalid operands for `movx`");
}

#[test]
fn what_rsasm_refuses_and_as_only_warns_about() {
    // AS warns and assembles a bit of another byte: 30H.1 is D2 81 there.
    refused("\tSETB 30H.1\n", "not bit addressable");
    refused("\tSETB 1FH.0\n", "not bit addressable");
    refused("\tSETB SBUF.1\n", "not bit addressable");
    // AS assembles `SETB A` as `DA A`.
    refused("\tSETB A\n", "invalid operands for `setb`");
}

#[test]
fn intel_hex_output_is_what_p2hex_writes() {
    let asm =
        assemble("\tORG 1235H\n\tLJMP 1235H\n\tDB 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17\n");
    assert!(!asm.diags.has_errors());
    let text = String::from_utf8(rsasm::output::ihex::build(&asm).unwrap()).unwrap();
    assert_eq!(
        text,
        ":101235000212350102030405060708090A0B0C0D05\n\
         :041245000E0F101167\n\
         :00000001FF\n"
    );
}

#[test]
fn timer2_names_match_as_on_the_8052() {
    let src = r#"        MOV T2CON,#0
        MOV RCAP2L,#034H
        MOV RCAP2H,#012H
        MOV TL2,RCAP2L
        MOV TH2,RCAP2H
        SETB cprl2
        CLR ct2
        SETB TR2
        SETB EXEN2
        SETB TCLK
        SETB RCLK
        CLR EXF2
        CLR TF2
        SETB ET2
        SETB PT2
        MOV C,T2CON.7
        JB TF2,$
"#;
    let expected = "75 c8 00 75 ca 34 75 cb 12 85 ca cc 85 cb cd d2 c8 c2 c9 d2 ca d2 cb d2 cc d2 cd c2 ce c2 cf d2 ad d2 bd a2 cf 20 cf fd";
    for cpu in ["8052", "i8052", "mcs52", "mcs-52"] {
        assert_eq!(arch::lookup(cpu).unwrap().name(), "8052");
        assert_eq!(image_for(cpu, src), expected);
    }
    for name in ["T2CON", "TL2", "TR2", "T2EX", "ET2", "PT2", "T2CON_3"] {
        assert!(
            assemble(&format!(" MOV A,{name}\n")).diags.has_errors(),
            "{name}"
        );
    }
}

#[test]
fn timer2_pins_and_sdcc_names() {
    // SDCC 4.4's 8052.h spells the mode bits with underscores.
    assert_eq!(
        image_for("8052", " SETB CP_RL2\n SETB c_t2\n CLR t2\n SETB T2EX\n"),
        "d2 c8 d2 c9 c2 90 d2 91"
    );
    assert_eq!(
        image_for(
            "8052",
            " DB T2CON_0,T2CON_1,T2CON_2,T2CON_3,t2con_4,t2con_5,t2con_6,t2con_7\n"
        ),
        "c8 c9 ca cb cc cd ce cf"
    );
}

#[test]
fn switching_8051_profiles_keeps_users_definitions_and_using() {
    for cpu in ["8051", "8052"] {
        let src =
            "P1 EQU 32\n .arch 8052\n SETB TR2\n USING 2\n MOV A,AR1\n .arch 8051\n MOV A,P1\n";
        assert_eq!(image_for(cpu, src), "d2 ca e5 11 e5 20");
    }
    check("T2CON DATA 34H\n.arch 8052\n MOV A,T2CON\n", "e5 34");
}

#[test]
fn gas_has_8052_bit_names_too() {
    let mut asm = Assembler::new(
        arch::lookup("8052").unwrap(),
        Options::new()
            .with_dialect(rsasm::lexer::Dialect::Gas)
            .with_relocatable(false),
    );
    asm.assemble_str("gas.s", " mov tl2,#0x12\n setb TR2\n clr T2CON.7\n");
    asm.finish();
    assert!(
        !asm.diags.has_errors(),
        "{}",
        asm.diags.render(&asm.sm, false)
    );
    assert_eq!(
        hex(&asm.section_bytes(SectionId(0))),
        "75 cc 12 d2 ca c2 cf"
    );
}
