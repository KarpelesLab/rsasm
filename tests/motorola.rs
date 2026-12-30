//! Flat-image instruction and layout tests. Expected opcodes and addressing
//! fields follow the Motorola programming references listed in docs/motorola.md.
#![cfg(feature = "retro")]

use rsasm::arch;
use rsasm::assembler::{Assembler, Options};
use rsasm::output::{Format, raw};

fn assemble(cpu: &str, source: &str) -> Result<Vec<u8>, String> {
    let cpu = arch::lookup(cpu).unwrap();
    let options = Options::new()
        .with_dialect(cpu.default_dialect())
        .with_format(Format::Binary);
    let mut asm = Assembler::new(cpu, options);
    asm.assemble_str("test.s", source);
    if !asm.finish() {
        return Err(asm.diags.render(&asm.sm, false));
    }
    raw::build(&asm).map_err(|e| e.to_string())
}

#[track_caller]
fn check(cpu: &str, src: &str, expected: &[u8]) {
    let got = assemble(cpu, src).unwrap_or_else(|e| panic!("{cpu}: {src}\n{e}"));
    assert_eq!(got, expected, "{cpu}: {src}");
}

#[track_caller]
fn reject(cpu: &str, src: &str) {
    assert!(assemble(cpu, src).is_err(), "{cpu} accepted {src}");
}

#[test]
fn m6800_addressing_matrix_and_origins() {
    check(
        "6800",
        "LDAA #$80\nldaa $fe\nldaa ,x\nldaa 255,x\nldaa >1\nstaa $1234",
        &[
            0x86, 0x80, 0x96, 0xfe, 0xa6, 0, 0xa6, 255, 0xb6, 0, 1, 0xb7, 0x12, 0x34,
        ],
    );
    check(
        "mc6800",
        "ORG $1000\nstart LDX #msg\nloop LDAA ,X\n INX\n BNE loop\n RTS\nmsg FCC \"Hi\"\n FCB 0\n FDB start\n RMB 2",
        &[
            0xce, 0x10, 9, 0xa6, 0, 8, 0x26, 0xfb, 0x39, b'H', b'i', 0, 0x10, 0, 0, 0,
        ],
    );
    check(
        "6800",
        "lda fwd\nbhs fwd\nfwd: lsr $01\njsr $10",
        &[0x96, 4, 0x24, 0, 0x74, 0, 1, 0xbd, 0, 0x10],
    );
    check(
        "6800",
        "org $fe\nldaa fwd\nfwd: nop",
        &[0xb6, 0x01, 0x01, 1],
    );
    for s in [
        "ldaa 256,x",
        "ldaa -1,x",
        "staa #1",
        "lda <256",
        "inx x",
        "ldaa 1,y",
        "mul",
        "brn *",
        "bra *+130",
        "bra *-127",
    ] {
        reject("6800", s);
    }
}

#[test]
fn m6801_and_m6803_add_the_double_accumulator() {
    for cpu in ["6801", "6803"] {
        check(
            cpu,
            "ldd #$1234\naddd $12\nsubd 2,x\nstd $abcd\nabx\nmul\npshx\npulx\nlsrd\nasld\nbrn *\njsr 9",
            &[
                0xcc, 0x12, 0x34, 0xd3, 0x12, 0xa3, 2, 0xfd, 0xab, 0xcd, 0x3a, 0x3d, 0x3c, 0x38, 4,
                5, 0x21, 0xfe, 0x9d, 9,
            ],
        );
        reject(cpu, "ldy #1");
    }
}

#[test]
fn hc11_prebytes_and_bit_branches() {
    // X and Y index prefixes change with the register being loaded.
    check(
        "68HC11",
        "ldy #$1234\nldx 1,y\nldy 2,x\nsty ,y\ncpy 3,x\ncpd 4,y\nxgdy",
        &[
            0x18, 0xce, 0x12, 0x34, 0xcd, 0xee, 1, 0x1a, 0xee, 2, 0x18, 0xef, 0, 0x1a, 0xac, 3,
            0xcd, 0xa3, 4, 0x18, 0x8f,
        ],
    );
    check(
        "hc11",
        "start: bset $12,#$80\nbclr 1,x,$7f\nbrclr 2,y,#1,start\nbrset 8,X $01 *",
        &[
            0x14, 0x12, 0x80, 0x1d, 1, 0x7f, 0x18, 0x1f, 2, 1, 0xf5, 0x1e, 8, 1, 0xfc,
        ],
    );
    for s in [
        "brset 1,#2",
        "bclr $100,1",
        "bset 1,y,#256",
        "brclr 1,u,2,*",
    ] {
        reject("68hc11", s);
    }
}

#[test]
fn m6809_indexed_postbytes_and_layout() {
    // The signed five-bit fields are embedded in the postbyte. Wider forms
    // keep that register selection and put the displacement after it.
    check(
        "6809",
        "lda ,x\nlda 0,x\nlda 15,y\nlda -16,u\nlda 16,s\nlda -17,x\nlda 127,x\nlda 128,x\nlda <1,y\nlda >1,u",
        &[
            0xa6, 0x84, 0xa6, 0, 0xa6, 0x2f, 0xa6, 0x50, 0xa6, 0xe8, 16, 0xa6, 0x88, 0xef, 0xa6,
            0x88, 127, 0xa6, 0x89, 0, 128, 0xa6, 0xa8, 1, 0xa6, 0xc9, 0, 1,
        ],
    );
    check(
        "6809",
        "lda ,x+\nldb ,--s\nldd [,y++]\nlda [a,u]\nlda [d,s]\nlda [$1234]\nlda [-1,x]",
        &[
            0xa6, 0x80, 0xe6, 0xe3, 0xec, 0xb1, 0xa6, 0xd6, 0xa6, 0xfb, 0xa6, 0x9f, 0x12, 0x34,
            0xa6, 0x98, 0xff,
        ],
    );
    check(
        "6809",
        "org $4000\nstart: leax next,pcr\nlda [start,pcr]\nnext: lbeq start\nlbra start",
        &[
            0x30, 0x8c, 3, 0xa6, 0x9c, 0xfa, 0x10, 0x27, 0xff, 0xf6, 0x16, 0xff, 0xf3,
        ],
    );
    let code = assemble("6809", "leay far,pcr\nrmb 128\nfar: rts").unwrap();
    assert_eq!(&code[..4], &[0x31, 0x8d, 0, 128]);
    for src in [
        "lda 1,x+",
        "lda [,x+]",
        "lda [,-y]",
        "lda <128,u",
        "lda 123,z",
        "lda [1,x",
        "leax #1",
        "lda ,x,y",
        "lda 65536,s",
        "stx #1",
    ] {
        reject("6809", src);
    }
}

#[test]
fn m6809_direct_page_and_register_masks() {
    check(
        "mc6809",
        "setdp $12\nlda $1234\nlda $34\n.setdp $3400\nldd $3412\nlda <$12\nlda >$3412",
        &[
            0x96, 0x34, 0xb6, 0, 0x34, 0xdc, 0x12, 0x96, 0x12, 0xb6, 0x34, 0x12,
        ],
    );
    check(
        "6809",
        "tfr d,x\nexg a,b\npshs cc,d,dp,x,y,u,pc\npulu s,pc\nswi2\nswi3",
        &[
            0x1f, 1, 0x1e, 0x89, 0x34, 255, 0x37, 0xc0, 0x10, 0x3f, 0x11, 0x3f,
        ],
    );
    for src in [
        "setdp $1001",
        "pshs s",
        "pshu u",
        "puls d,b",
        "tfr x,b",
        "tfm x+,y+",
        "pshsw",
        "lda 1,w",
    ] {
        reject("6809", src);
    }
}

#[test]
fn hd6309_registers_block_transfers_and_masks() {
    check(
        "hd6309",
        "ldq #$12345678\nstq $12\nldw #$3456\naddr x,d\ncmpr e,f\nsexw\nldmd #1\nmuld #$0102",
        &[
            0xcd, 0x12, 0x34, 0x56, 0x78, 0x10, 0xdd, 0x12, 0x10, 0x86, 0x34, 0x56, 0x10, 0x30,
            0x10, 0x10, 0x37, 0xef, 0x14, 0x11, 0x3d, 1, 0x11, 0x8f, 1, 2,
        ],
    );
    check(
        "6309",
        "tfm x+,y+\ntfm x-,y-\ntfm d+,u\ntfm s,x+\nband a,1,2,$11\naim #1,[2,y]\neim #2,$1234\ntim #$80,1",
        &[
            0x11, 0x38, 0x12, 0x11, 0x39, 0x12, 0x11, 0x3a, 3, 0x11, 0x3b, 0x41, 0x11, 0x30, 0x4a,
            0x11, 0x62, 1, 0xb8, 2, 0x75, 2, 0x12, 0x34, 0xb, 0x80, 1,
        ],
    );
    check(
        "6309",
        "lda e,x\nlda f,y\nlda w,s\nlda ,w\nlda [,w]\nlda 1,w\nlda [,w++]\nlda ,--w",
        &[
            0xa6, 0x87, 0xa6, 0xaa, 0xa6, 0xee, 0xa6, 0x8f, 0xa6, 0x90, 0xa6, 0xaf, 0, 1, 0xa6,
            0xd0, 0xa6, 0xef,
        ],
    );
    for s in [
        "tfm x+,y-",
        "tfm w+,u+",
        "band x,0,0,0",
        "stbt b,8,0,0",
        "lda ,w+",
        "lda <1,w",
        "sta #$12",
    ] {
        reject("6309", s);
    }
}

#[test]
fn turbo9_uses_the_sequential_arithmetic_unit_opcodes() {
    // turbo9team/turbo9 rtl/urtl/turbo9_urtl.asm has FDIV on page 2 at $19.
    check(
        "turbo9",
        "emul\nemuls\nidiv\nediv\nedivs\nidivs\nfdiv\nlda ,x+",
        &[
            0x14, 0x15, 0x18, 0x10, 0x14, 0x10, 0x15, 0x10, 0x18, 0x10, 0x19, 0xa6, 0x80,
        ],
    );
    reject("turbo9", "sexw");
    reject("6809", "ediv");
}

#[test]
fn konami_address_and_transfer_postbytes() {
    check(
        "052001",
        "lda #$12\nlda $12\nlda $1234\nlda [$1234]\nlda [<$12]\nlda ,x\nlda [,x+]\nlda ,--s\nlda [d,u]\nlda 128,y",
        &[
            0x10, 0x12, 0x12, 0xc4, 0x12, 0x12, 7, 0x12, 0x34, 0x12, 0xf, 0x12, 0x34, 0x12, 0xcc,
            0x12, 0x12, 0x26, 0x12, 0x28, 0x12, 0x63, 0x12, 0xdf, 0x12, 0x35, 0, 0x80,
        ],
    );
    check(
        "konami-2",
        "tfr d,x\nexg a,b\npshs d,x,u\npulu cc,x,s,pc\nsetln #$80\nbmove y,x,u\nmove\nmulxy\ndivxb\nabsd",
        &[
            0x3f, 0xa1, 0x3e, 0x10, 0x0c, 0x56, 0x0f, 0xd1, 0x38, 0x80, 0xb6, 0xb7, 0xb4, 0xb5,
            0xce,
        ],
    );
    // On the Konami chip the indexed PC base precedes the offset bytes.
    check(
        "konami2",
        "org $8000\nstart: leax next,pcr\nnext: lda [start,pc]\ndbjnz start\nlbeq start",
        &[8, 0x74, 1, 0x12, 0x7c, 0xfb, 0xac, 0xf8, 0x7b, 0xff, 0xf5],
    );
    for src in [
        "bset",
        "lsrdi #2",
        "clrd",
        "incw ,x",
        "tfr x,d",
        "exg cc,a",
        "move x,y,u",
        "lda 1,x+",
        "sta #2",
    ] {
        reject("konami2", src);
    }
}

#[test]
fn extended_konami_word_operations() {
    for cpu in ["konami2ext", "052526", "053248"] {
        check(
            cpu,
            "lsrdi #4\naslwa 1,y\nclrd\nincw [d,u]\ntstw $1234\nbset a,x,u\nbsetw d,x,u\nnop",
            &[
                0xb8, 4, 0xbf, 0x34, 1, 0xc2, 0xc7, 0xdf, 0xcb, 7, 0x12, 0x34, 0xcf, 0xd0, 0xae,
            ],
        );
        reject(cpu, "bset d,x,u");
        reject(cpu, "lsrdi $12");
    }
}
