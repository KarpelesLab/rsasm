//! ISA boundaries and addressing modes added by derivatives of the original
//! 6502 and Z80. Run in the conventional eight-bit source dialect.
#![cfg(feature = "retro")]

mod common;
use common::{assemble_flat_dialect, hex, text_dialect};
use rsasm::lexer::Dialect::EightBit;

#[track_caller]
fn enc(cpu: &str, src: &str, expected: &str) {
    assert_eq!(
        hex(&text_dialect(cpu, EightBit, src)),
        expected,
        "{cpu}: {src}"
    );
}

#[track_caller]
fn reject(cpu: &str, src: &str) {
    let asm = assemble_flat_dialect(cpu, EightBit, &format!("    {src}"), 0);
    assert!(asm.diags.has_errors(), "{cpu} accepted {src}");
}

#[test]
fn cmos_manufacturers_have_distinct_opcode_sets() {
    for cpu in ["65sc02", "r65c02"] {
        enc(
            cpu,
            "lda ($12)\nstz $12\nphx\nbra *",
            "b2 12 64 12 da 80 fe",
        );
        reject(cpu, "wai");
        reject(cpu, "stp");
    }
    for line in ["rmb0 $10", "smb 3,$10", "bbr0 $10,*", "bbs 4,$10,*"] {
        reject("65sc02", line);
    }
    enc(
        "r65c02",
        "rmb0 $10\nsmb 3,$10\nbbr0 $10,*\nbbs 4,$10,*",
        "07 10 b7 10 0f 10 fd cf 10 fd",
    );
    enc(
        "csg4510",
        "map\neom\nlda ($12),z\nbsr *",
        "5c ea b2 12 63 fe ff",
    );
    for line in ["aug", "ldq ($12)", "lda [$12],z", "wai"] {
        reject("4510", line);
    }
    enc(
        "6502",
        ".psc02\nstz 4\n.setcpu \"R65C02\"\nsmb1 $20\n.p4510\nmap\n.pc02\nwai",
        "64 04 97 20 5c cb",
    );
}

#[test]
fn wdc_cmos_additions() {
    enc(
        "65c02",
        "ora ($21)\nand ($21)\neor ($21)\nadc ($21)\nsta ($21)\nlda ($21)\ncmp ($21)\nsbc ($21)",
        "12 21 32 21 52 21 72 21 92 21 b2 21 d2 21 f2 21",
    );
    enc(
        "65c02",
        "tsb $21\ntrb $3456\ninc a\ndec\nbit #$ff\nbit $21,x\nbit $3456,x\njmp ($21,x)",
        "04 21 1c 56 34 1a 3a 89 ff 34 21 3c 56 34 7c 21 00",
    );
    enc(
        "w65c02",
        "stz $21\nstz $21,x\nstz $3456\nstz $3456,x\nphx\nphy\nply\nplx\nwai\nstp",
        "64 21 74 21 9c 56 34 9e 56 34 da 5a 7a fa cb db",
    );
    reject("65c02", "lda ($1234)");
    reject("6502", "stz $34");
}

#[test]
fn direct_page_bits_and_relative_targets() {
    enc(
        "65c02",
        "top: smb7 $12\nrmb 1,$12\nbbs 6,$12,top\nbbr0 $12,exit\nnop\nexit:",
        "f7 12 17 12 ef 12 f9 0f 12 01 ea",
    );
    for s in [
        "rmb 8,0",
        "smb -1,1",
        "smb7 $100",
        "bbr3 $40",
        "bbs0 $50,140",
    ] {
        reject("65c02", s);
    }
}

#[test]
fn dtv_reuses_the_cmos_indirect_opcodes() {
    enc(
        "dtv",
        "here: sac #1\nsir #$f2\nbra here",
        "32 01 42 f2 12 fa",
    );
    enc("65c02", "here: bra here", "80 fe");
    reject("dtv02", "stz $20");
    reject("65c02", "sac #$40");
}

#[test]
fn hudson_direct_page_and_block_transfers() {
    enc(
        "hu6280",
        "lda $20fe\nsta ($2001),y\nsta $2100\ntst #1,$2010\ntst #2,$2010,x\ntst #3,$3456\ntst #4,$3456,x",
        "a5 fe 91 01 8d 00 21 83 01 10 a3 02 10 93 03 56 34 b3 04 56 34",
    );
    enc(
        "huc6280",
        "tii $1234,$4567,$89ab\ntdd 1,2,3\ntin 4,5,6\ntia 7,8,9\ntai 10,11,12",
        "73 34 12 67 45 ab 89 c3 01 00 02 00 03 00 d3 04 00 05 00 06 00 e3 07 00 08 00 09 00 f3 0a 00 0b 00 0c 00",
    );
    enc(
        "huc6280",
        "sax\nsay\nsxy\ncla\nclx\ncly\nst0 #1\nst1 #2\nst2 #3\ntma #4\ntam #5\ncsl\ncsh\nset\nhere: bsr here",
        "22 42 02 62 82 c2 03 01 13 02 23 03 43 04 53 05 54 d4 f4 44 fe",
    );
    reject("huc6280", "tst #0,$33,y");
    reject("huc6280", "tii $1,$2");
    reject("huc6280", "wai");
}

fn wdc_matrix() -> [&'static str; 16] {
    // W65C816S data sheet, opcode matrix. The sample addresses force the
    // desired width without relying on the assembler's mode tables.
    [
        "brk 0|ora (1,x)|cop 1|ora 1,s|tsb 1|ora 1|asl 1|ora [1]|php|ora #1|asl|phd|tsb 256|ora 256|asl 256|ora $123456",
        "bpl *|ora (1),y|ora (1)|ora (1,s),y|trb 1|ora 1,x|asl 1,x|ora [1],y|clc|ora 256,y|inc a|tcs|trb 256|ora 256,x|asl 256,x|ora $123456,x",
        "jsr 256|and (1,x)|jsl $123456|and 1,s|bit 1|and 1|rol 1|and [1]|plp|and #1|rol|pld|bit 256|and 256|rol 256|and $123456",
        "bmi *|and (1),y|and (1)|and (1,s),y|bit 1,x|and 1,x|rol 1,x|and [1],y|sec|and 256,y|dec a|tsc|bit 256,x|and 256,x|rol 256,x|and $123456,x",
        "rti|eor (1,x)|wdm 1|eor 1,s|mvp #1,#2|eor 1|lsr 1|eor [1]|pha|eor #1|lsr|phk|jmp 256|eor 256|lsr 256|eor $123456",
        "bvc *|eor (1),y|eor (1)|eor (1,s),y|mvn #1,#2|eor 1,x|lsr 1,x|eor [1],y|cli|eor 256,y|phy|tcd|jml $123456|eor 256,x|lsr 256,x|eor $123456,x",
        "rts|adc (1,x)|per *|adc 1,s|stz 1|adc 1|ror 1|adc [1]|pla|adc #1|ror|rtl|jmp (256)|adc 256|ror 256|adc $123456",
        "bvs *|adc (1),y|adc (1)|adc (1,s),y|stz 1,x|adc 1,x|ror 1,x|adc [1],y|sei|adc 256,y|ply|tdc|jmp (256,x)|adc 256,x|ror 256,x|adc $123456,x",
        "bra *|sta (1,x)|brl *|sta 1,s|sty 1|sta 1|stx 1|sta [1]|dey|bit #1|txa|phb|sty 256|sta 256|stx 256|sta $123456",
        "bcc *|sta (1),y|sta (1)|sta (1,s),y|sty 1,x|sta 1,x|stx 1,y|sta [1],y|tya|sta 256,y|txs|txy|stz 256|sta 256,x|stz 256,x|sta $123456,x",
        "ldy #1|lda (1,x)|ldx #1|lda 1,s|ldy 1|lda 1|ldx 1|lda [1]|tay|lda #1|tax|plb|ldy 256|lda 256|ldx 256|lda $123456",
        "bcs *|lda (1),y|lda (1)|lda (1,s),y|ldy 1,x|lda 1,x|ldx 1,y|lda [1],y|clv|lda 256,y|tsx|tyx|ldy 256,x|lda 256,x|ldx 256,y|lda $123456,x",
        "cpy #1|cmp (1,x)|rep #1|cmp 1,s|cpy 1|cmp 1|dec 1|cmp [1]|iny|cmp #1|dex|wai|cpy 256|cmp 256|dec 256|cmp $123456",
        "bne *|cmp (1),y|cmp (1)|cmp (1,s),y|pei (1)|cmp 1,x|dec 1,x|cmp [1],y|cld|cmp 256,y|phx|stp|jmp [256]|cmp 256,x|dec 256,x|cmp $123456,x",
        "cpx #1|sbc (1,x)|sep #1|sbc 1,s|cpx 1|sbc 1|inc 1|sbc [1]|inx|sbc #1|nop|xba|cpx 256|sbc 256|inc 256|sbc $123456",
        "beq *|sbc (1),y|sbc (1)|sbc (1,s),y|pea 256|sbc 1,x|inc 1,x|sbc [1],y|sed|sbc 256,y|plx|xce|jsr (256,x)|sbc 256,x|inc 256,x|sbc $123456,x",
    ]
}

#[test]
fn all_256_wdc_opcodes() {
    let rows = wdc_matrix();
    assert!(rows.iter().all(|row| row.split('|').count() == 16));
    for cpu in ["65802", "65816"] {
        let mut size = 0;
        for (op, src) in rows.iter().flat_map(|s| s.split('|')).enumerate() {
            let bytes = text_dialect(cpu, EightBit, src);
            assert_eq!(bytes.first(), Some(&(op as u8)), "{cpu}: {src}");
            size += bytes.len();
        }
        assert_eq!(size, 559, "W65C816 matrix size from ca65");
    }
}

#[test]
fn wdc_register_widths_banks_and_long_branches() {
    enc(
        "65816",
        ".a16\nlda #$1234\nbit #$7890\nldx #1\n.i16\nldy #$2345\nrep #$30\n.a8\nadc #$42\nsep #$10\ncpx #$3456\n.i8\ncpy #4",
        "a9 34 12 89 90 78 a2 01 a0 45 23 c2 30 69 42 e2 10 e0 56 34 c0 04",
    );
    enc(
        "65802",
        "mvn #1,#2\nmvp $123456,$789abc\nsta (5,s),y\nlda [$12],y\njml [$1234]\njsr ($2345,x)\npea $4321\npei ($32)",
        "54 02 01 44 78 12 93 05 b7 12 dc 34 12 fc 45 23 f4 21 43 d4 32",
    );
    enc(
        "65816",
        "loop: brl done\nper loop\ndone: jsl $123456\nlda f:$12,x\n.setdp $8000\nlda $8012\nlda a:$8012",
        "82 03 00 62 fa ff 22 56 34 12 bf 12 00 00 a5 12 ad 12 80",
    );
    for s in [
        "adc #$100",
        "lda f:$12,y",
        "sta $100,s",
        "jsl $1000000",
        "rmb0 $00",
        "lda [$100]",
        "mvn #0",
    ] {
        reject("65816", s);
    }
}

#[test]
fn wdc_smart_follows_only_known_rep_and_sep_masks() {
    for cpu in ["65802", "65816"] {
        enc(cpu, "rep #$30\nlda #1\nldx #1", "c2 30 a9 01 a2 01");
        enc(
            cpu,
            "mask = $20\n.smart\nrep #mask\nlda #1\nldx #1\nrep #$11\nbit #$1234\nldy #$5678\nsep #$20\nlda #3\ncpx #4\nsep #$10\nldx #5",
            "c2 20 a9 01 00 a2 01 c2 11 89 34 12 a0 78 56 e2 20 a9 03 e0 04 00 e2 10 a2 05",
        );
        enc(
            cpu,
            ".smart on\nrep #$30\n.a8\nlda #1\nldx #1\n.smart off\nsep #$30\nldx #1\n.i8\nldx #1",
            "c2 30 a9 01 a2 01 00 e2 30 a2 01 00 a2 01",
        );
        enc(
            cpu,
            ".smart +\nrep #$30\n.smart -\nsep #$30\nlda #1\nldx #1",
            "c2 30 e2 30 a9 01 00 a2 01 00",
        );
        let asm =
            assemble_flat_dialect(cpu, EightBit, ".smart on\nrep #mask\nlda #1\nmask = $30", 0);
        let report = asm.diags.render(&asm.sm, false);
        assert!(!asm.diags.has_errors(), "{report}");
        assert!(report.contains("cannot track processor status"), "{report}");
        assert_eq!(
            hex(&asm.section_bytes(rsasm::section::SectionId(0))),
            "c2 30 a9 01"
        );
        reject(cpu, ".smart true");
        reject(cpu, ".smart on\nsep #$20\nlda #$100");
    }
    reject("65c02", ".smart on");
}

#[test]
fn commodore_65ce02_opcodes_and_branch_sizes() {
    enc(
        "65ce02",
        "cle\nsee\ntsy\ntys\ninz\ndez\nneg\nasr\nasr $34\nasr $34,x\ntaz\ntza\ntab\ntba\nphz\nplz",
        "02 03 0b 2b 1b 3b 42 43 44 34 54 34 4b 6b 5b 7b db fb",
    );
    enc(
        "65ce02",
        "ldz #1\nldz $12\nldz $2345,x\ncpz #1\ncpz $12\ncpz $2345\nstx $2345,y\nsty $2345,x",
        "a3 01 ab 12 00 bb 45 23 c2 01 d4 12 dc 45 23 9b 45 23 8b 45 23",
    );
    enc(
        "65ce02",
        "jsr ($1234)\njsr ($1234,x)\nrts #4\nlda (1,sp),y\nsta (1,s),y\nadc (2),z\nphw #$1234\nphw $1234\naug $123456",
        "22 34 12 23 34 12 62 04 e2 01 82 01 72 02 f4 34 12 fc 34 12 5c 56 34 12",
    );
    enc(
        "65ce02",
        "inw $34\ndew $34\nasw $1234\nrow $1234\nsmb0 1\nrmb7 2",
        "e3 34 c3 34 cb 34 12 eb 34 12 87 01 77 02",
    );
    // The base address is PC+2 even when the instruction occupies three bytes.
    enc(
        "65ce02",
        "top: bsr top\nlbra top\nbne top\nbne.w top\nbpl $300",
        "63 fe ff 83 fb ff d0 f8 d3 f6 ff 13 f3 02",
    );
    let bytes = text_dialect("65ce02", EightBit, "bcs endlabel\n.res 128\nendlabel:");
    assert_eq!(&bytes[..3], &[0xb3, 0x81, 0]);
    reject("65ce02", "lda [$22],z");
    reject("65ce02", "stp");
    reject("65ce02", "lda ($23)");
}

#[test]
fn commodore_branch_and_quad_aliases_share_their_canonical_encodings() {
    for cpu in ["65ce02", "4510", "45gs02"] {
        for (name, op) in [
            ("bpl", 0x13),
            ("bmi", 0x33),
            ("bvc", 0x53),
            ("bvs", 0x73),
            ("bra", 0x83),
            ("bcc", 0x93),
            ("bcs", 0xb3),
            ("bne", 0xd3),
            ("beq", 0xf3),
        ] {
            for alias in [format!("l{name}"), format!("{name}.w"), format!("{name}.l")] {
                let src = format!("{alias} *");
                assert_eq!(
                    text_dialect(cpu, EightBit, &src),
                    [op, 0xfe, 0xff],
                    "{cpu} {src}"
                );
            }
        }
    }
    enc(
        "45gs02",
        "oraq $12\ncmpq $12\nincq q\ndecq q",
        "42 42 05 12 42 42 c5 12 42 42 1a 42 42 3a",
    );
    reject("65ce02", "oraq $12");
    reject("65c02", "lbne *");
}

#[test]
fn mega65_extended_addresses_and_q_register() {
    enc(
        "45gs02",
        "map\neom\nlda [$23],z\nsta ($12),z\nldq ($42)\nstq [$34]\nadcq $12\nsbcq $1234",
        "5c ea ea b2 23 92 12 42 42 b2 42 42 42 ea 92 34 42 42 65 12 42 42 ed 34 12",
    );
    enc(
        "mega65",
        "orq $12\nandq $12\neorq $12\ncpq $12\nbitq $12\ninq q\ndeq\nasrq $12,x\nrorq $1234,x",
        "42 42 05 12 42 42 25 12 42 42 45 12 42 42 c5 12 42 42 24 12 42 42 1a 42 42 3a 42 42 54 12 42 42 7e 34 12",
    );
    for bad in [
        "ldq #1",
        "bitq $1234,x",
        "stq $34,x",
        "lda [$12],y",
        "ldq [$100]",
        "aug $123456",
    ] {
        reject("45gs02", bad);
    }
}

#[test]
fn intel_8085_interrupt_masks() {
    enc("8085", "rim\nori $20\nsim\nhlt", "20 f6 20 30 76");
    reject("8080", "rim");
    reject("8085", "sim a");
    reject("i8085", "jr start");
}

#[test]
fn hd64180_extended_ed_page() {
    enc(
        "64180",
        "mlt bc\nmlt de\nmlt hl\nmlt sp\nslp\notim\notdm\notimr\notdmr",
        "ed 4c ed 5c ed 6c ed 7c ed 76 ed 83 ed 8b ed 93 ed 9b",
    );
    enc(
        "z180",
        "port = $21\nin0 a,(port)\nout0 ($45),b\ntst c\ntst a,(hl)\ntst $67\ntstio $89",
        "ed 38 21 ed 01 45 ed 0c ed 34 ed 64 67 ed 74 89",
    );
    enc(
        "z80",
        "ld a,(data0)\nld (data0),hl\ndata0: nop",
        "3a 06 00 22 06 00 00",
    );
    for bad in [
        "mlt ix",
        "in0 a,($100)",
        "out0 (c),b",
        "sll a",
        "tst (ix+3)",
        "ld e,ixh",
    ] {
        reject("z180", bad);
    }
    reject("z80", "mlt bc");
}

#[test]
fn game_boy_reassigned_and_unique_opcodes() {
    enc(
        "gbz80",
        "LD A,[($C000+2)]\nLD [hL],B\nBIT 7,[HL]\nLDI [hL],A\nLDD A,[HL]",
        "fa 02 c0 70 cb 7e 22 3a",
    );
    for invalid in [
        "ld a,[hl)",
        "ld a,(hl]",
        "ld a,[hl]+1",
        "ld a,[hl],[bc]",
        "ld a,[]",
        "ld a,[[hl]]",
    ] {
        reject("gbz80", invalid);
    }
    reject("z80", "ld a,[hl]");
    enc(
        "gbz80",
        "ld [hl+],a\nld a,[hl-]\nldd (hl),a\nldi a,(hl)\nld a,(hli)\nld (hld),a",
        "22 3a 32 2a 2a 32",
    );
    enc(
        "sm83",
        "ldh [$ff42],a\nldh a,[$43]\nld a,[$ff00+c]\nld [c],a\nld ($1234),sp\nld a,($1234)\nld [$2345],a",
        "e0 42 f0 43 f2 e2 08 34 12 fa 34 12 ea 45 23",
    );
    enc(
        "gbz80",
        "add sp,-128\nld hl,sp+127\nldhl sp,-1\njp hl\nreti\nstop",
        "e8 80 f8 7f f8 ff e9 d9 10 00",
    );
    enc(
        "gbz80",
        "swap b\nswap c\nswap d\nswap e\nswap h\nswap l\nswap [hl]\nswap a",
        "cb 30 cb 31 cb 32 cb 33 cb 34 cb 35 cb 36 cb 37",
    );
    for bad in [
        "exx",
        "djnz 0",
        "ldir",
        "sll a",
        "reti 1",
        "in a,(c)",
        "ret m",
        "jp pe,0",
        "call po,0",
        "ld a,(ix+1)",
        "ld a,i",
        "ld hl,($1234)",
        "adc hl,bc",
        "ldh [$fc00],a",
        "ld hl,sp+128",
        "add sp,-129",
    ] {
        reject("gbz80", bad);
    }
}

#[test]
fn rabbit_2000_system_banked_and_alternate_registers() {
    enc(
        "rcm2k",
        "ipset 0\nipset 1\nipset 2\nipset 3\nipres\npush ip\npop ip\nld eir,a\nld iir,a\nld a,eir\nld a,iir\nld xpc,a\nld a,xpc",
        "ed 46 ed 56 ed 4e ed 5e ed 5d ed 76 ed 7e ed 47 ed 4f ed 57 ed 5f ed 67 ed 77",
    );
    enc(
        "rcm2",
        "altd ioi ld a,(hl)\nioe ld (ix+5),a\nld a',b\nld bc',de\nld hl',bc\nex de',hl\nex (sp),hl",
        "76 d3 7e db dd 77 05 76 78 ed 41 ed 69 e3 ed 54",
    );
    enc(
        "rcm2000",
        "ljp $123456\nlcall $12,$3456\nlret\nmul\nadd sp,-2\nbool ix\nand hl,de\nor iy,de\nrr hl\nrl de\nrr de",
        "c7 56 34 12 cf 56 34 12 ed 45 f7 27 fe dd cc dc fd ec fc f3 fb",
    );
    enc(
        "rcm2k",
        "ld hl,ix\nld iy,hl\nld hl,(sp+200)\nld (sp+3),iy\nld hl,(hl-3)\nld (ix+1),hl\nldp hl,(iy)\nldp ($1234),ix",
        "dd 7c fd 7d c4 c8 fd d4 03 dd e4 fd f4 01 fd 6c dd 65 34 12",
    );
    for bad in [
        "ldisr",
        "push su",
        "call nz,$2000",
        "ld a,ixh",
        "ld i,a",
        "rst $30",
        "halt",
        "daa",
        "di",
        "ei",
        "ipset 4",
        "ioi ioe ld a,(hl)",
        "ioi add a,b",
        "ld hl,(sp-1)",
        "ld hl,(hl+128)",
    ] {
        reject("rcm2k", bad);
    }
    reject("z80", "ld a',b");
}

#[test]
fn rabbit_3000a_extra_instructions() {
    enc(
        "rcm3k",
        "idet\npush su\npop su\nsetusr\nsures\nsyscall\nrdmode\nldisr\nlddsr\nlsidr\nlsddr\nlsir\nlsdr\numa\nums",
        "5b ed 66 ed 6e ed 6f ed 7d ed 75 ed 7f ed 90 ed 98 ed d0 ed d8 ed f0 ed f8 ed c0 ed c8",
    );
    reject("rcm3", "mulu");
    reject("rcm3k", "ld jkhl,1");
}

#[test]
fn rabbit_4000_native_mode_and_alu() {
    enc(
        "rcm3k",
        "ld b,c\nld a,b\nld a,a\nadd a,e\nxor (hl)",
        "41 78 7f 83 ae",
    );
    enc(
        "rcm4k",
        "ld b,c\nld a,b\nld a,a\nadd a,e\nxor (hl)\nld (hl),c\nld a,(iy+1)\nld b',c",
        "7f 41 78 7f 7f 7f 83 7f ae 71 fd 7e 01 76 7f 41",
    );
    enc(
        "rcm4",
        "rl hl\nrl bc\nrr bc\nrlc de\nrrc bc\nclr hl\nneg hl\ntest bcde\ntest iy\ncp hl,-1\ncp hl,de\nsub hl,jk\nxor hl,de",
        "42 62 63 50 61 bf 4d dd 5c fd 4c 48 ff ed 48 45 54",
    );
    enc(
        "rcm4000",
        "mul\nmulu\nsbox a\nibox a\ncbm $81\ncopy\ncopyr\nexp\nfsyscall\nsysret\nsetsysp $1234\nsetusrp $4567",
        "f7 a7 ed 02 ed 12 ed 00 81 ed 80 ed 88 ed d9 ed 55 ed 83 ed b1 34 12 ed b5 67 45",
    );
    enc(
        "rcm4k",
        "add jkhl,bcde\nsub jkhl,bcde\nand jkhl,bcde\nor jkhl,bcde\nxor jkhl,bcde\ncp jkhl,bcde\nex jkhl,bcde\nex bc',hl\nex jk',hl",
        "ed c6 ed d6 ed e6 ed f6 ed ee ed 58 b4 ed 74 ed 7c",
    );
    enc(
        "rcm4k",
        "rlc 1,bcde\nrrc 8,jkhl\nrl 2,bcde\nrr 4,jkhl\nsla 1,bcde\nsra 2,jkhl\nsll 4,bcde\nsrl 1,jkhl\nrlb a,bcde\nrrb a,jkhl",
        "dd 48 fd 5f dd 69 fd 7b dd 88 fd 99 dd ab fd b8 dd 6f fd 7f",
    );
}

#[test]
fn rabbit_4000_addresses_and_control_flow() {
    enc(
        "rcm4k",
        "ld pw,$12345678\nld px,py+ix\nld px,py+hl\nld px,(py+hl)\nldl py,ix\nld (px+hl),bcde\nld px,(sp+3)\nldf px,($123456)\nld jkhl,(py+4)\nld hl,(pz+bc)",
        "ed 0c 78 56 34 12 6d 64 6d 6e 6d 6a dd ac dd 1d ed 14 03 ed 18 56 34 12 fd 2e 04 ed 36",
    );
    enc(
        "rcm4k",
        "ld hl,(sp+hl)\nld jkhl,(sp+hl)\nld bcde,(ix-1)\nld bcde,-4\nld (pz-2),de\nld de,(px+hl)\nld a,(ix+a)\nld a,(pw+hl)\nldf bcde,($123456)\nldf ($456789),iy",
        "ed fe fd fe dd ce ff a3 fc 6d 71 fe 6d 52 dd 06 8b dd 0a 56 34 12 ed 3b 89 67 45",
    );
    enc(
        "rcm4k",
        "push pw\npop pz\npush bcde\npop jkhl\npush $1234\nconvc px\nconvd py\nldl pz,(sp+5)",
        "ed c5 ed f1 dd f5 fd f1 ed a5 34 12 ed 1e ed 2f ed 33 05",
    );
    enc(
        "rcm4k",
        "top: jre top\njre nz,top\njr gtu,top\ndwjnz top\njp lt,$1234\nflag gt,hl\ncall (ix)\nllcall (jkhl)\nlljp $1122,$3344\nllcall $12345678\nlljp c,$89ab,$cdef\nllret",
        "98 fd ff ed c3 f9 ff a8 f7 ed 10 f4 b2 34 12 ed a4 dd ea ed fa 87 44 33 22 11 8f 78 56 34 12 ed da ef cd ab 89 ed 8b",
    );
    for bad in [
        "ld bcde,128",
        "ld pw,(sp-1)",
        "ldf a,($1000000)",
        "ld px,(pz-129)",
        "rlc 3,bcde",
        "sll a",
        "ld jkhl,pw+hl",
        "call z,10",
    ] {
        reject("rcm4k", bad);
    }
}

#[test]
fn direct_page_base_changes_which_addresses_can_use_a_short_operand() {
    enc(
        "huc6280",
        "lda $12\nlda z:$12\nlda $2012\nlda a:$2012",
        "ad 12 00 a5 12 a5 12 ad 12 20",
    );
    enc(
        "65816",
        ".setdp $80\nlda $7f\nlda $80\nlda $17f\nlda $180",
        "ad 7f 00 a5 00 a5 ff ad 80 01",
    );
}

#[test]
fn rabbit_prefixes_require_an_applicable_destination_or_bus_access() {
    enc("rcm2k", "altd rlca\nioi ldir", "76 07 d3 ed b0");
    for line in [
        "altd nop",
        "altd push hl",
        "altd ld (hl),a",
        "altd ld ix,4",
        "ioi jp (hl)",
        "ioe ld hl,(sp+1)",
        "ioi ldf a,($123456)",
    ] {
        reject("rcm4k", line);
    }
    enc(
        "rcm2k",
        "altd ioi adc a,(ix-1)\nioe inc (hl)\naltd ld hl,(sp+3)",
        "76 d3 dd 8e ff db 34 76 c4 03",
    );
}

#[test]
fn dtv_only_exposes_its_supported_nmos_subset() {
    enc(
        "dtv",
        "rla (1,x)\nrla 1\nrla $1234\nrla (1),y\nrla 1,x\nrla $1234,y\nrla $1234,x",
        "23 01 27 01 2f 34 12 33 01 37 01 3b 34 12 3f 34 12",
    );
    enc(
        "6502dtv",
        "rra 1,x\nlax #1\nlax 1,y\nlas $2345,y\nshx $1234,y\nshy $1234,x\nanc #2\nalr #3\narr #4\naxs #5",
        "77 01 ab 01 b7 01 bb 45 23 9e 34 12 9c 34 12 0b 02 4b 03 6b 04 cb 05",
    );
    enc(
        "dtv",
        "nop\nnop #1\nnop 1\nnop 1,x\nnop $1234\nnop $1234,x",
        "ea 80 01 04 01 14 01 0c 34 12 1c 34 12",
    );
    for bad in ["slo $12", "rla #1", "rra ($30),z", "sta ($12),z", "dcp $34"] {
        reject("dtv", bad);
    }
    reject("6502", "rla $12");
}

#[test]
fn commodore_reserved_and_alternate_syntax() {
    enc(
        "65ce02",
        "aug\nretaddr: lbsr retaddr",
        "5c 00 00 00 63 fe ff",
    );
    enc(
        "45gs02",
        "ldq ($32),z\nldq [$34],z\nstq ($56)\nstq [$78]",
        "42 42 b2 32 42 42 ea b2 34 42 42 92 56 42 42 ea 92 78",
    );
    reject("45gs02", "stq [$34],z");
}

#[test]
fn intel_8085_undocumented_slots() {
    enc(
        "8085",
        "dsub\narhl\nrdel\nldhi $34\nldsi $56\nrstv\nshlx\njnx5 $1234\nlhlx\njx5 $2345",
        "08 10 18 28 34 38 56 cb d9 dd 34 12 ed fd 45 23",
    );
    reject("8080", "dsub");
    reject("8085", "ldhi $100");
    reject("8085", "jx5");
}

#[test]
fn z80_indexed_cb_register_writeback() {
    // Same program as GNU as -march=z80+full.
    enc(
        "z80",
        "rlc (ix+5),a\nsla (iy-3),l\nsll (ix+1),d\nres 3,(iy),b\nset 7,(ix-2),h",
        "dd cb 05 07 fd cb fd 25 dd cb 01 32 fd cb 00 98 dd cb fe fc",
    );
    enc("z80", "sli a\nsl1 (ix),c", "cb 37 dd cb 00 31");
    for cpu in ["z180", "rcm2k", "rcm3k", "rcm4k", "gbz80"] {
        reject(cpu, "rlc (ix+5),a");
        reject(cpu, "set 1,(iy),d");
    }
    for line in [
        "rlc (hl),a",
        "rr (ix),ixh",
        "bit 1,(ix),a",
        "set 3,(iy),(hl)",
        "sla (ix+128),c",
    ] {
        reject("z80", line);
    }
}

#[test]
fn page_and_bank_operands_check_forward_references_at_final_width() {
    enc(
        "gbz80",
        "ldh (lo_addr),a\nldh a,[hi_addr]\nlo_addr = $12\nhi_addr = $ff44",
        "e0 12 f0 44",
    );
    reject("gbz80", "ldh (bad),a\nbad = $feff");
    reject("gbz80", "ldh a,($10000)");
    enc(
        "65816",
        "mvn src,dst\nsrc = $123456\ndst = $abcdef",
        "54 ab 12",
    );
    reject("65816", "mvn src,#1\nsrc = $1000000");
    reject("65816", "mvp #0,-1");
}

#[test]
fn all_sm83_opcodes() {
    // Pan Docs primary opcode table. An empty entry is an unused opcode or
    // the CB prefix, which gets its own complete walk below.
    let first = [
        "nop|ld bc,1|ld (bc),a|inc bc|inc b|dec b|ld b,1|rlca|ld (1),sp|add hl,bc|ld a,(bc)|dec bc|inc c|dec c|ld c,1|rrca",
        "stop|ld de,1|ld (de),a|inc de|inc d|dec d|ld d,1|rla|jr 0|add hl,de|ld a,(de)|dec de|inc e|dec e|ld e,1|rra",
        "jr nz,0|ld hl,1|ld (hl+),a|inc hl|inc h|dec h|ld h,1|daa|jr z,0|add hl,hl|ld a,(hl+)|dec hl|inc l|dec l|ld l,1|cpl",
        "jr nc,0|ld sp,1|ld (hl-),a|inc sp|inc (hl)|dec (hl)|ld (hl),1|scf|jr c,0|add hl,sp|ld a,(hl-)|dec sp|inc a|dec a|ld a,1|ccf",
    ];
    let last = [
        "ret nz|pop bc|jp nz,1|jp 1|call nz,1|push bc|add a,1|rst 0|ret z|ret|jp z,1||call z,1|call 1|adc a,1|rst 8",
        "ret nc|pop de|jp nc,1||call nc,1|push de|sub 1|rst 16|ret c|reti|jp c,1||call c,1||sbc a,1|rst 24",
        "ldh (1),a|pop hl|ld (c),a|||push hl|and 1|rst 32|add sp,1|jp hl|ld (1),a||||xor 1|rst 40",
        "ldh a,(1)|pop af|ld a,(c)|di||push af|or 1|rst 48|ld hl,sp+1|ld sp,hl|ld a,(1)|ei|||cp 1|rst 56",
    ];
    let regs = ["b", "c", "d", "e", "h", "l", "(hl)", "a"];
    let alu = [
        "add a,", "adc a,", "sub ", "sbc a,", "and ", "xor ", "or ", "cp ",
    ];
    let check = |opcode: usize, src: &str| {
        let bytes = text_dialect("gbz80", EightBit, src);
        assert_eq!(bytes.first(), Some(&(opcode as u8)), "{src}");
    };
    let mut count = 0;
    for (base, rows) in [(0, first), (0xc0, last)] {
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.split('|').count(), 16);
            for (j, src) in row.split('|').enumerate() {
                if !src.is_empty() {
                    check(base + i * 16 + j, src);
                    count += 1;
                }
            }
        }
    }
    for (i, d) in regs.iter().enumerate() {
        for (j, s) in regs.iter().enumerate() {
            let ld = if i == 6 && j == 6 {
                "halt".to_string()
            } else {
                format!("ld {d},{s}")
            };
            check(0x40 + i * 8 + j, &ld);
            check(0x80 + i * 8 + j, &format!("{}{s}", alu[i]));
            count += 2;
        }
    }
    assert_eq!(count, 244);
    for op in 0..=255u8 {
        let dest = regs[(op & 7) as usize];
        let y = (op >> 3) & 7;
        let src = match op >> 6 {
            0 => format!(
                "{} {dest}",
                ["rlc", "rrc", "rl", "rr", "sla", "sra", "swap", "srl"][y as usize]
            ),
            1 => format!("bit {y},{dest}"),
            2 => format!("res {y},{dest}"),
            _ => format!("set {y},{dest}"),
        };
        assert_eq!(text_dialect("gbz80", EightBit, &src), [0xcb, op], "{src}");
    }
}

// Start with the shared CMOS slots in the WDC matrix above. Fill in the
// Rockwell bit columns and then each derivative's reassigned slots using
// the respective CPU maps. An empty cell has no documented instruction.
fn cmos_sample(cpu: &str, op: usize, wdc: &str) -> String {
    if op & 7 == 7 {
        if cpu == "65sc02" {
            return String::new();
        }
        let bit = op >> 4 & 7;
        let arg = if cpu == "huc6280" { "$2020" } else { "$20" };
        return match op & 0x88 {
            0 => format!("rmb{bit} {arg}"),
            8 => format!("bbr{bit} {arg},*"),
            0x80 => format!("smb{bit} {arg}"),
            _ => format!("bbs{bit} {arg},*"),
        };
    }
    if op == 0 {
        return "brk".into();
    }
    if matches!(cpu, "65ce02" | "4510" | "45gs02") {
        if op & 0x1f == 0x12 {
            return format!("{wdc},z");
        }
        return match op {
            0x02 => "cle",
            0x03 => "see",
            0x0b => "tsy",
            0x13 => "lbpl *",
            0x1b => "inz",
            0x22 => "jsr (256)",
            0x23 => "jsr (256,x)",
            0x2b => "tys",
            0x33 => "lbmi *",
            0x3b => "dez",
            0x42 => "neg",
            0x43 => "asr",
            0x44 => "asr 1",
            0x4b => "taz",
            0x53 => "lbvc *",
            0x54 => "asr 1,x",
            0x5b => "tab",
            0x5c if cpu == "65ce02" => "aug",
            0x5c => "map",
            0x62 => "rtn #1",
            0x63 => "bsr *",
            0x6b => "tza",
            0x73 => "lbvs *",
            0x7b => "tba",
            0x82 => "sta (1,sp),y",
            0x83 => "lbra *",
            0x8b => "sty 256,x",
            0x93 => "lbcc *",
            0x9b => "stx 256,y",
            0xa3 => "ldz #1",
            0xab => "ldz 256",
            0xb3 => "lbcs *",
            0xbb => "ldz 256,x",
            0xc2 => "cpz #1",
            0xc3 => "dew 1",
            0xcb => "asw 256",
            0xd3 => "lbne *",
            0xd4 => "cpz 1",
            0xdb => "phz",
            0xdc => "cpz 256",
            0xe2 => "lda (1,sp),y",
            0xe3 => "inw 1",
            0xeb => "row 256",
            0xf3 => "lbeq *",
            0xf4 => "phw #1",
            0xfb => "plz",
            0xfc => "phw 256",
            _ => wdc,
        }
        .into();
    }
    let base = match op {
        0xcb | 0xdb if cpu == "65c02" => wdc,
        0x02 | 0x22 | 0x42 | 0x44 | 0x54 | 0x5c | 0x62 | 0x82 | 0xc2 | 0xd4 | 0xdc | 0xe2
        | 0xf4 | 0xfc => "",
        _ if op & 7 == 3 => "",
        _ => wdc,
    };
    if matches!(cpu, "65sc02" | "r65c02" | "65c02") {
        return base.into();
    }
    match op {
        0x02 => "sxy",
        0x03 => "st0 #1",
        0x13 => "st1 #1",
        0x22 => "sax",
        0x23 => "st2 #1",
        0x42 => "say",
        0x43 => "tma #1",
        0x44 => "bsr *",
        0x53 => "tam #1",
        0x54 => "csl",
        0x62 => "cla",
        0x73 => "tii 1,2,3",
        0x82 => "clx",
        0x83 => "tst #1,$2020",
        0x93 => "tst #1,256",
        0xa3 => "tst #1,$2020,x",
        0xb3 => "tst #1,256,x",
        0xc2 => "cly",
        0xc3 => "tdd 1,2,3",
        0xd3 => "tin 1,2,3",
        0xd4 => "csh",
        0xe3 => "tia 1,2,3",
        0xf3 => "tai 1,2,3",
        0xf4 => "set",
        _ if base.ends_with(" 1") || base.contains(" 1,") => return base.replace(" 1", " $2001"),
        _ if base.contains("(1") => return base.replace("(1", "($2001"),
        _ => base,
    }
    .into()
}

#[test]
fn complete_cmos_primary_opcode_maps() {
    // Image lengths from vasm for WDC/Hudson and 64tass for the
    // other CMOS and Commodore parts. MAP is three bytes shorter than AUG.
    for (cpu, expected, size) in [
        ("65sc02", 178, 375),
        ("r65c02", 210, 455),
        ("65c02", 212, 457),
        ("65ce02", 256, 556),
        ("4510", 256, 553),
        ("45gs02", 256, 553),
        ("huc6280", 234, 525),
    ] {
        let (mut count, mut total) = (0, 0);
        for (op, wdc) in wdc_matrix().iter().flat_map(|r| r.split('|')).enumerate() {
            let src = cmos_sample(cpu, op, wdc);
            if !src.is_empty() {
                let bytes = text_dialect(cpu, EightBit, &src);
                assert_eq!(bytes.first(), Some(&(op as u8)), "{cpu} {src}");
                total += bytes.len();
                count += 1;
            }
        }
        assert_eq!((count, total), (expected, size), "{cpu}");
    }
}
