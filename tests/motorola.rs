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
