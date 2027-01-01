//! The newer system and utility instructions: CET, Key Locker, TSX,
//! user interrupts, the `0F 01` group's later additions, and the handful of
//! one-off extensions each processor generation brought.
//!
//! Most are legacy-encoded with a mandatory prefix. Their shapes
//! are the base set's, and so are the conventions, with a few specific to
//! this group:
//!
//! - an instruction whose register operand is an address (`umonitor`,
//!   `movdir64b`, the implicit `monitor` operands) takes its size from the
//!   address size, so a 32-bit register in 64-bit mode asks for a `67` prefix
//!   rather than being an error;
//! - the shadow-stack and state-save instructions spell their 64-bit forms as
//!   separate mnemonics (`incsspq`, `xsave64`), each with `REX.W`;
//! - `rdpid` and `senduipi` take a 64-bit register without `REX.W`.

use super::{
    ADDR16, ADDR32, CONDITIONS, Def, ModRm, NO_REX_W, NO_REX2, NO64, NO66, ONLY64, Op, Tbl, Vk,
    add, d,
};

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// A legacy row with a mandatory prefix.
fn pre(ops: Vec<Op>, pfx: u8, opcode: &[u8], modrm: ModRm, opsize: u8) -> Def {
    d(ops, opcode, modrm, opsize).pfx(pfx)
}

fn install_fixed(t: &mut Tbl) {
    #[rustfmt::skip]
    const NONE: &[(&str, &[u8])] = &[
        ("getsec", &[0x0f, 0x37]),
        // Zhaoxin GMI Reference, sections 1–3. All operands are implicit.
        ("sm2", &[0xf2, 0x0f, 0xa6, 0xc0]),
        ("sm3", &[0xf3, 0x0f, 0xa6, 0xe8]),
        ("sm4", &[0xf3, 0x0f, 0xa7, 0xf0]),
        ("pconfig", &[0x0f, 0x01, 0xc5]),
        ("pbndkb", &[0x0f, 0x01, 0xc7]),
        ("mcommit", &[0xf3, 0x0f, 0x01, 0xfa]),
        ("erets", &[0xf2, 0x0f, 0x01, 0xca]),
        ("eretu", &[0xf3, 0x0f, 0x01, 0xca]),
        ("wrmsrns", &[0x0f, 0x01, 0xc6]),
        ("rdmsrlist", &[0xf2, 0x0f, 0x01, 0xc6]),
        ("wrmsrlist", &[0xf3, 0x0f, 0x01, 0xc6]),
        ("xend", &[0x0f, 0x01, 0xd5]),
        ("xtest", &[0x0f, 0x01, 0xd6]),
        ("serialize", &[0x0f, 0x01, 0xe8]),
        ("xsusldtrk", &[0xf2, 0x0f, 0x01, 0xe8]),
        ("xresldtrk", &[0xf2, 0x0f, 0x01, 0xe9]),
        ("setssbsy", &[0xf3, 0x0f, 0x01, 0xe8]),
        ("saveprevssp", &[0xf3, 0x0f, 0x01, 0xea]),
        ("uiret", &[0xf3, 0x0f, 0x01, 0xec]),
        ("testui", &[0xf3, 0x0f, 0x01, 0xed]),
        ("clui", &[0xf3, 0x0f, 0x01, 0xee]),
        ("stui", &[0xf3, 0x0f, 0x01, 0xef]),
        ("rdpkru", &[0x0f, 0x01, 0xee]),
        ("wrpkru", &[0x0f, 0x01, 0xef]),
        ("rdpru", &[0x0f, 0x01, 0xfd]),
        ("wbnoinvd", &[0xf3, 0x0f, 0x09]),
    ];
    for &(mnem, bytes) in NONE {
        add(t, mnem, vec![d(vec![], bytes, ModRm::None, 0)]);
    }
    // These instructions exist only in long mode.
    for mnem in [
        "uiret",
        "testui",
        "clui",
        "stui",
        "rdmsrlist",
        "wrmsrlist",
        "erets",
        "eretu",
        "pbndkb",
    ] {
        if let Some(defs) = t.get_mut(mnem) {
            defs[0].flags |= ONLY64;
        }
    }

    // `monitor`, `mwait` and their AMD `x` twins name their implicit
    // registers optionally. The address register's size is the address size;
    // the rest are always 32 bits, or 64 where long mode allows it.
    for (mnem, op) in [("monitor", 0xc8u8), ("monitorx", 0xfa)] {
        let bytes = [0x0f, 0x01, op];
        let fx = |names: [&'static str; 3]| names.iter().map(|n| Op::Fixed(n)).collect();
        add(
            t,
            mnem,
            vec![
                d(vec![], &bytes, ModRm::None, 0),
                d(fx(["rax", "ecx", "edx"]), &bytes, ModRm::None, 0).flags(ONLY64),
                d(fx(["rax", "rcx", "rdx"]), &bytes, ModRm::None, 0).flags(ONLY64),
                d(fx(["eax", "ecx", "edx"]), &bytes, ModRm::None, 0).flags(ADDR32),
                d(fx(["ax", "ecx", "edx"]), &bytes, ModRm::None, 0).flags(ADDR16 | NO64),
            ],
        );
    }
    for (mnem, op, third) in [
        ("mwait", 0xc9u8, None),
        ("mwaitx", 0xfb, Some(("ebx", "rbx"))),
    ] {
        let bytes = [0x0f, 0x01, op];
        let mut short = vec![Op::Fixed("eax"), Op::Fixed("ecx")];
        let mut long = vec![Op::Fixed("rax"), Op::Fixed("rcx")];
        if let Some((e, r)) = third {
            short.push(Op::Fixed(e));
            long.push(Op::Fixed(r));
        }
        add(
            t,
            mnem,
            vec![
                d(vec![], &bytes, ModRm::None, 0),
                d(short, &bytes, ModRm::None, 0),
                d(long, &bytes, ModRm::None, 0).flags(ONLY64),
            ],
        );
    }
    let clzero = [0x0f, 0x01, 0xfc];
    add(
        t,
        "clzero",
        vec![
            d(vec![], &clzero, ModRm::None, 0),
            d(vec![Op::Fixed("rax")], &clzero, ModRm::None, 0).flags(ONLY64),
            d(vec![Op::Fixed("eax")], &clzero, ModRm::None, 0).flags(ADDR32),
            d(vec![Op::Fixed("ax")], &clzero, ModRm::None, 0).flags(ADDR16 | NO64),
        ],
    );

    // TSX: an abort code, and a transaction's fallback address.
    add(
        t,
        "xabort",
        vec![d(vec![Op::Imm8uGas], &[0xc6, 0xf8], ModRm::None, 0)],
    );
    add(
        t,
        "xbegin",
        vec![d(vec![Op::Rel(4)], &[0xc7, 0xf8], ModRm::None, 0)],
    );
    // HRESET's ModRM is fixed, and the reset request comes in `eax`.
    add(
        t,
        "hreset",
        vec![pre(
            vec![Op::Imm8uGas],
            0xf3,
            &[0x0f, 0x3a, 0xf0, 0xc0],
            ModRm::None,
            0,
        )],
    );
}

fn install_registers(t: &mut Tbl) {
    // A register sized by the mode's address size.
    let by_address = |pfx: u8, opcode: &[u8], ext: u8| {
        vec![
            pre(vec![Op::R(8)], pfx, opcode, ModRm::Ext(ext), 0).flags(ONLY64),
            pre(vec![Op::R(4)], pfx, opcode, ModRm::Ext(ext), 0).flags(ADDR32),
            pre(vec![Op::R(2)], pfx, opcode, ModRm::Ext(ext), 0).flags(ADDR16 | NO64),
        ]
    };
    add(t, "umonitor", by_address(0xf3, &[0x0f, 0xae], 6));

    // Intel FRED specification, LKGS. All spellings read a 16-bit
    // selector. A wider register name changes neither 66 nor REX.W.
    let lkgs = |op, bits| {
        pre(vec![op], 0xf2, &[0x0f, 0x00], ModRm::Ext(6), bits).flags(ONLY64 | NO66 | NO_REX_W)
    };
    add(
        t,
        "lkgs",
        vec![lkgs(Op::Rm(2), 16), lkgs(Op::R(4), 32), lkgs(Op::R(8), 64)],
    );

    // The FS and GS base loads and stores: 32 or 64 bits, long mode only.
    for (mnem, ext) in [
        ("rdfsbase", 0u8),
        ("rdgsbase", 1),
        ("wrfsbase", 2),
        ("wrgsbase", 3),
    ] {
        add(
            t,
            mnem,
            vec![
                pre(vec![Op::R(4)], 0xf3, &[0x0f, 0xae], ModRm::Ext(ext), 32).flags(ONLY64 | NO66),
                pre(vec![Op::R(8)], 0xf3, &[0x0f, 0xae], ModRm::Ext(ext), 64).flags(ONLY64),
            ],
        );
    }
    add(
        t,
        "rdpid",
        vec![
            pre(vec![Op::R(4)], 0xf3, &[0x0f, 0xc7], ModRm::Ext(7), 0).flags(NO64),
            pre(vec![Op::R(8)], 0xf3, &[0x0f, 0xc7], ModRm::Ext(7), 0).flags(ONLY64),
        ],
    );
    add(
        t,
        "senduipi",
        vec![pre(vec![Op::R(8)], 0xf3, &[0x0f, 0xc7], ModRm::Ext(6), 0).flags(ONLY64)],
    );
    add(
        t,
        "ptwrite",
        vec![
            pre(vec![Op::Rm(4)], 0xf3, &[0x0f, 0xae], ModRm::Ext(4), 32).flags(NO66),
            pre(vec![Op::Rm(8)], 0xf3, &[0x0f, 0xae], ModRm::Ext(4), 64).flags(ONLY64),
        ],
    );
    // WAITPKG: a TSC deadline, with the rest of it in `edx:eax`.
    for (mnem, pfx) in [("tpause", 0x66u8), ("umwait", 0xf2)] {
        add(
            t,
            mnem,
            vec![
                pre(vec![Op::R(4)], pfx, &[0x0f, 0xae], ModRm::Ext(6), 0),
                pre(
                    vec![Op::R(4), Op::Fixed("edx"), Op::Fixed("eax")],
                    pfx,
                    &[0x0f, 0xae],
                    ModRm::Ext(6),
                    0,
                ),
            ],
        );
    }
    // CET shadow stacks.
    for (stem, opcode, ext) in [
        ("incssp", &[0x0fu8, 0xae] as &[u8], 5u8),
        ("rdssp", &[0x0f, 0x1e], 1),
    ] {
        add(
            t,
            leak(format!("{stem}d")),
            vec![pre(vec![Op::R(4)], 0xf3, opcode, ModRm::Ext(ext), 32).flags(NO66)],
        );
        add(
            t,
            leak(format!("{stem}q")),
            vec![pre(vec![Op::R(8)], 0xf3, opcode, ModRm::Ext(ext), 64).flags(ONLY64)],
        );
    }
    add(
        t,
        "rstorssp",
        vec![pre(vec![Op::M(8)], 0xf3, &[0x0f, 0x01], ModRm::Ext(5), 0)],
    );
    add(
        t,
        "clrssbsy",
        vec![pre(vec![Op::M(8)], 0xf3, &[0x0f, 0xae], ModRm::Ext(6), 0)],
    );
    for (stem, pfx, op) in [("wrss", 0x00u8, 0xf6u8), ("wruss", 0x66, 0xf5)] {
        add(
            t,
            leak(format!("{stem}d")),
            vec![
                pre(
                    vec![Op::M(4), Op::R(4)],
                    pfx,
                    &[0x0f, 0x38, op],
                    ModRm::Reg,
                    32,
                )
                .flags(NO66),
            ],
        );
        add(
            t,
            leak(format!("{stem}q")),
            vec![
                pre(
                    vec![Op::M(8), Op::R(8)],
                    pfx,
                    &[0x0f, 0x38, op],
                    ModRm::Reg,
                    64,
                )
                .flags(ONLY64),
            ],
        );
    }

    // Direct stores, and the work queue submissions whose register is the
    // destination address: sized by the address size like `umonitor`'s.
    add(
        t,
        "movdiri",
        vec![
            pre(
                vec![Op::M(4), Op::R(4)],
                0,
                &[0x0f, 0x38, 0xf9],
                ModRm::Reg,
                32,
            )
            .flags(NO66),
            pre(
                vec![Op::M(8), Op::R(8)],
                0,
                &[0x0f, 0x38, 0xf9],
                ModRm::Reg,
                64,
            )
            .flags(ONLY64),
        ],
    );
    for (mnem, pfx) in [("movdir64b", 0x66u8), ("enqcmd", 0xf2), ("enqcmds", 0xf3)] {
        let esc = [0x0f, 0x38, 0xf8];
        add(
            t,
            mnem,
            vec![
                pre(vec![Op::R(8), Op::M(0)], pfx, &esc, ModRm::Reg, 0).flags(ONLY64),
                pre(vec![Op::R(4), Op::M(0)], pfx, &esc, ModRm::Reg, 0).flags(ADDR32),
                pre(vec![Op::R(2), Op::M(0)], pfx, &esc, ModRm::Reg, 0).flags(ADDR16 | NO64),
            ],
        );
    }

    // RAO-INT: atomic updates of a memory operand.
    for (mnem, pfx) in [
        ("aadd", 0x00u8),
        ("aand", 0x66),
        ("aor", 0xf2),
        ("axor", 0xf3),
    ] {
        let esc = [0x0f, 0x38, 0xfc];
        add(
            t,
            mnem,
            vec![
                pre(vec![Op::M(4), Op::R(4)], pfx, &esc, ModRm::Reg, 32).flags(NO66),
                pre(vec![Op::M(8), Op::R(8)], pfx, &esc, ModRm::Reg, 64).flags(ONLY64),
            ],
        );
    }

    // CMPccXADD, one VEX opcode per condition, long mode only.
    for &(cc, n) in CONDITIONS {
        let mnem = leak(format!("cmp{cc}xadd"));
        for w in [4u8, 8] {
            add(
                t,
                mnem,
                vec![
                    d(
                        vec![Op::M(w), Op::R(w), Op::NdsR(w)],
                        &[0xe0 + n],
                        ModRm::Reg,
                        w * 8,
                    )
                    .pfx(0x66)
                    .map(2)
                    .vex(128)
                    .flags(ONLY64),
                ],
            );
        }
    }
}

fn install_memory(t: &mut Tbl) {
    // Cache and prefetch hints on memory of any size.
    for (mnem, pfx, opcode, ext) in [
        ("clflushopt", 0x66u8, &[0x0fu8, 0xae] as &[u8], 7u8),
        ("clwb", 0x66, &[0x0f, 0xae], 6),
        ("cldemote", 0x00, &[0x0f, 0x1c], 0),
        ("prefetchwt1", 0x00, &[0x0f, 0x0d], 2),
        ("prefetchit0", 0x00, &[0x0f, 0x18], 7),
        ("prefetchit1", 0x00, &[0x0f, 0x18], 6),
        ("prefetchrst2", 0x00, &[0x0f, 0x18], 4),
    ] {
        add(
            t,
            mnem,
            vec![pre(vec![Op::M(0)], pfx, opcode, ModRm::Ext(ext), 0)],
        );
    }
    // MOVRS: a load that reads its memory at most once, at any width.
    add(
        t,
        "movrs",
        vec![
            d(vec![Op::R(1), Op::M(1)], &[0x0f, 0x38, 0x8a], ModRm::Reg, 8),
            d(
                vec![Op::R(2), Op::M(2)],
                &[0x0f, 0x38, 0x8b],
                ModRm::Reg,
                16,
            ),
            d(
                vec![Op::R(4), Op::M(4)],
                &[0x0f, 0x38, 0x8b],
                ModRm::Reg,
                32,
            ),
            d(
                vec![Op::R(8), Op::M(8)],
                &[0x0f, 0x38, 0x8b],
                ModRm::Reg,
                64,
            ),
        ],
    );
    // The 64-bit state saves under their own names. The extended ones are out
    // of APX's reach, as their unsuffixed spellings are.
    for (mnem, opcode, ext, egpr) in [
        ("fxsave64", &[0x0fu8, 0xae] as &[u8], 0u8, true),
        ("fxrstor64", &[0x0f, 0xae], 1, true),
        ("xsave64", &[0x0f, 0xae], 4, false),
        ("xrstor64", &[0x0f, 0xae], 5, false),
        ("xsaveopt64", &[0x0f, 0xae], 6, false),
        ("xrstors64", &[0x0f, 0xc7], 3, false),
        ("xsavec64", &[0x0f, 0xc7], 4, false),
        ("xsaves64", &[0x0f, 0xc7], 5, false),
    ] {
        let extra = if egpr { 0 } else { NO_REX2 };
        add(
            t,
            mnem,
            vec![d(vec![Op::M(0)], opcode, ModRm::Ext(ext), 64).flags(ONLY64 | extra)],
        );
    }

    // Key Locker.
    let x = Vk::Xmm;
    add(
        t,
        "loadiwkey",
        vec![pre(
            vec![Op::V(x), Op::V(x)],
            0xf3,
            &[0x0f, 0x38, 0xdc],
            ModRm::Reg,
            0,
        )],
    );
    // The key handle's 32-bit registers take a `66` in 16-bit mode from GNU
    // as, which sizes them like any other 32-bit operand; llvm-mc leaves it
    // out. rsasm follows GNU as.
    for (mnem, op) in [("encodekey128", 0xfau8), ("encodekey256", 0xfb)] {
        add(
            t,
            mnem,
            vec![pre(
                vec![Op::R(4), Op::R(4)],
                0xf3,
                &[0x0f, 0x38, op],
                ModRm::Reg,
                32,
            )],
        );
    }
    for (mnem, op) in [
        ("aesenc128kl", 0xdcu8),
        ("aesdec128kl", 0xdd),
        ("aesenc256kl", 0xde),
        ("aesdec256kl", 0xdf),
    ] {
        add(
            t,
            mnem,
            vec![pre(
                vec![Op::V(x), Op::M(0)],
                0xf3,
                &[0x0f, 0x38, op],
                ModRm::Reg,
                0,
            )],
        );
    }
    for (mnem, ext) in [
        ("aesencwide128kl", 0u8),
        ("aesdecwide128kl", 1),
        ("aesencwide256kl", 2),
        ("aesdecwide256kl", 3),
    ] {
        add(
            t,
            mnem,
            vec![pre(
                vec![Op::M(0)],
                0xf3,
                &[0x0f, 0x38, 0xd8],
                ModRm::Ext(ext),
                0,
            )],
        );
    }
}

/// Intel ISA Extensions, "URDMSR", "UWRMSR", "RDMSR" and "WRMSRNS".
/// The MSR number goes in ModRM.reg or the trailing unsigned imm32.
/// The data register always uses ModRM.rm, including on a read. These
/// 64-bit-only instructions have W=0 regardless of register width.
fn install_msr(t: &mut Tbl) {
    for (name, opcode, pfx, read) in [
        ("rdmsr", 0xf6, 0xf2, true),
        ("wrmsrns", 0xf6, 0xf3, false),
        ("urdmsr", 0xf8, 0xf2, true),
        ("uwrmsr", 0xf8, 0xf3, false),
    ] {
        let ops = |number| {
            let data = Op::GprRm(8);
            if read {
                vec![data, number]
            } else {
                vec![number, data]
            }
        };
        if opcode == 0xf8 {
            let reg = pre(ops(Op::R(8)), pfx, &[0x0f, 0x38, opcode], ModRm::Reg, 0);
            add(t, name, vec![reg.flags(ONLY64)]);
        }
        let imm = pre(ops(Op::UImm(4)), pfx, &[opcode], ModRm::Ext(0), 0);
        add(t, name, vec![imm.vex(128).map(7).flags(ONLY64)]);
    }
}

/// VIA and Zhaoxin PadLock. XSTORE permits the F3 repeat prefix and
/// the other operations require it. Store the fixed ModRM separately
/// so a REX2 prefix, when requested, can absorb the 0F escape.
fn install_padlock(t: &mut Tbl) {
    for (name, map, byte) in [
        ("xstore", 0xa7, 0xc0),
        ("xstorerng", 0xa7, 0xc0),
        ("xcryptecb", 0xa7, 0xc8),
        ("xcryptcbc", 0xa7, 0xd0),
        ("xcryptctr", 0xa7, 0xd8),
        ("xcryptcfb", 0xa7, 0xe0),
        ("xcryptofb", 0xa7, 0xe8),
        ("xrng2", 0xa7, 0xf8),
        ("montmul", 0xa6, 0xc0),
        ("xsha1", 0xa6, 0xc8),
        ("xsha256", 0xa6, 0xd0),
        ("xsha384", 0xa6, 0xd8),
        ("xsha512", 0xa6, 0xe0),
        ("montmul2", 0xa6, 0xf0),
        ("xmodexp", 0xa6, 0xf8),
    ] {
        let pp = if name.starts_with("xstore") { 0 } else { 0xf3 };
        let row = d(vec![], &[0x0f, map], ModRm::None, 0).pfx(pp).suffix(byte);
        add(t, name, vec![row.flags(super::REP_OK)]);
    }
}

pub fn install(t: &mut Tbl) {
    install_padlock(t);
    install_fixed(t);
    install_registers(t);
    install_memory(t);
    install_msr(t);
}
