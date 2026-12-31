//! The instruction table.
//!
//! RISC-V is regular enough that a definition is just an operand shape plus a
//! word with every operand field left at zero: opcode, `funct3`, `funct7` and
//! any register the encoding pins down (the `rs2` of `fsqrt.s`, say) are all
//! baked into `base`.

use super::isa_data::Ext;

#[path = "scalar_data.rs"]
mod scalar_data;

/// How an instruction's operands are spelled and where they go.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `rd, rs1, rs2`
    R,
    /// `rd, rs1` with a fixed immediate or second register.
    Unary,
    /// A cache block address with zero offset.
    Cache,
    /// A cache block address with a 32-byte-aligned offset.
    Prefetch,
    /// `rd, rs1, simm12`
    I,
    /// `rd, rs1, shamt`
    Shift,
    /// `rd, rs1, shamt`, with the shift amount capped at 31 on RV64 too
    ShiftW,
    /// `rd, off(rs1)`
    Load,
    /// `rs2, off(rs1)`
    Store,
    /// `rs1, rs2, target`
    Branch,
    /// `rd, imm20`
    U,
    /// `rd, target`, or `target` with `ra` implied
    Jal,
    /// `rd, rs1, imm`, `rd, off(rs1)`, or a bare `rs1`
    Jalr,
    /// `rd, rs2, (rs1)`
    Amo,
    /// `rd, (rs1)` — the load half of a reservation pair
    AmoLoad,
    /// A store-release, `rs2, (rs1)`.
    AmoStore,
    /// `frd, off(rs1)`
    FLoad,
    /// `frs2, off(rs1)`
    FStore,
    /// `frd, frs1, frs2`
    F3,
    /// `frd, frs1`
    F2,
    /// `frd, frs1, frs2, frs3`
    F4,
    /// `rd, frs1, frs2`
    FCmp,
    /// `rd, frs1`
    FToX,
    /// `frd, rs1`
    XToF,
    /// `rd, csr, rs1`
    Csr,
    /// `rd, csr, uimm5`
    CsrI,
    /// `fence`, optionally `fence pred, succ`
    Fence,
    /// No operands.
    Nullary,
}

/// Only assembles for RV64.
pub const RV64: u8 = 1 << 0;
/// Takes an optional trailing rounding mode.
pub const RM: u8 = 1 << 1;
pub(super) const RV32: u8 = 1 << 2;
const OR_ZBKB: u8 = 1 << 3;
const OR_ZBKC: u8 = 1 << 4;
pub(super) const AND_ZACAS: u8 = 1 << 5;

pub struct Def {
    pub name: &'static str,
    pub kind: Kind,
    pub base: u32,
    pub flags: u8,
    pub(super) extension: Option<Ext>,
}

impl Def {
    /// Shared instructions can be provided by either extension.
    pub(super) fn requirement(&self, state: &crate::arch::ArchState) -> Option<Ext> {
        if self.flags & OR_ZBKB != 0 && super::isa::has(state, Ext::Zbkb)
            || self.flags & OR_ZBKC != 0 && super::isa::has(state, Ext::Zbkc)
        {
            None
        } else {
            self.extension
        }
    }
}

const fn d(name: &'static str, kind: Kind, base: u32) -> Def {
    Def {
        name,
        kind,
        base,
        flags: 0,
        extension: None,
    }
}

const fn d64(name: &'static str, kind: Kind, base: u32) -> Def {
    Def {
        flags: RV64,
        ..d(name, kind, base)
    }
}

/// Assign the narrowest extension that provides the instruction.
/// For instance, M implies Zmmul, but only M provides division.
const fn ext(name: &'static str, kind: Kind, base: u32, extension: Ext, flags: u8) -> Def {
    Def {
        name,
        kind,
        base,
        flags,
        extension: Some(extension),
    }
}

use Kind::*;

#[rustfmt::skip]
pub static TABLE: &[Def] = &[
    // ---- RV32I ----
    d("lui",    U,      0x0000_0037),
    d("auipc",  U,      0x0000_0017),
    d("jal",    Jal,    0x0000_006f),
    d("jalr",   Jalr,   0x0000_0067),
    d("beq",    Branch, 0x0000_0063),
    d("bne",    Branch, 0x0000_1063),
    d("blt",    Branch, 0x0000_4063),
    d("bge",    Branch, 0x0000_5063),
    d("bltu",   Branch, 0x0000_6063),
    d("bgeu",   Branch, 0x0000_7063),
    d("lb",     Load,   0x0000_0003),
    d("lh",     Load,   0x0000_1003),
    d("lw",     Load,   0x0000_2003),
    d("lbu",    Load,   0x0000_4003),
    d("lhu",    Load,   0x0000_5003),
    d("sb",     Store,  0x0000_0023),
    d("sh",     Store,  0x0000_1023),
    d("sw",     Store,  0x0000_2023),
    d("addi",   I,      0x0000_0013),
    d("slti",   I,      0x0000_2013),
    d("sltiu",  I,      0x0000_3013),
    d("xori",   I,      0x0000_4013),
    d("ori",    I,      0x0000_6013),
    d("andi",   I,      0x0000_7013),
    d("slli",   Shift,  0x0000_1013),
    d("srli",   Shift,  0x0000_5013),
    d("srai",   Shift,  0x4000_5013),
    d("add",    R,      0x0000_0033),
    d("sub",    R,      0x4000_0033),
    d("sll",    R,      0x0000_1033),
    d("slt",    R,      0x0000_2033),
    d("sltu",   R,      0x0000_3033),
    d("xor",    R,      0x0000_4033),
    d("srl",    R,      0x0000_5033),
    d("sra",    R,      0x4000_5033),
    d("or",     R,      0x0000_6033),
    d("and",    R,      0x0000_7033),
    d("fence",  Fence,  0x0000_000f),
    ext("fence.i", Nullary, 0x0000_100f, Ext::Zifencei, 0),
    d("fence.tso", Nullary, 0x8330_000f),
    d("ecall",  Nullary, 0x0000_0073),
    d("ebreak", Nullary, 0x0010_0073),
    d("unimp",  Nullary, 0xc000_1073),
    d("wfi",    Nullary, 0x1050_0073),
    d("mret",   Nullary, 0x3020_0073),
    d("sret",   Nullary, 0x1020_0073),
    d("dret",   Nullary, 0x7b20_0073),

    // ---- RV64I ----
    d64("lwu",   Load,   0x0000_6003),
    d64("ld",    Load,   0x0000_3003),
    d64("sd",    Store,  0x0000_3023),
    d64("addiw", I,      0x0000_001b),
    d64("slliw", ShiftW, 0x0000_101b),
    d64("srliw", ShiftW, 0x0000_501b),
    d64("sraiw", ShiftW, 0x4000_501b),
    d64("addw",  R,      0x0000_003b),
    d64("subw",  R,      0x4000_003b),
    d64("sllw",  R,      0x0000_103b),
    d64("srlw",  R,      0x0000_503b),
    d64("sraw",  R,      0x4000_503b),

    // ---- M ----
    ext("mul",    R, 0x0200_0033, Ext::Zmmul, 0),
    ext("mulh",   R, 0x0200_1033, Ext::Zmmul, 0),
    ext("mulhsu", R, 0x0200_2033, Ext::Zmmul, 0),
    ext("mulhu",  R, 0x0200_3033, Ext::Zmmul, 0),
    ext("div",    R, 0x0200_4033, Ext::M, 0),
    ext("divu",   R, 0x0200_5033, Ext::M, 0),
    ext("rem",    R, 0x0200_6033, Ext::M, 0),
    ext("remu",   R, 0x0200_7033, Ext::M, 0),
    ext("mulw",  R, 0x0200_003b, Ext::Zmmul, RV64),
    ext("divw",  R, 0x0200_403b, Ext::M, RV64),
    ext("divuw", R, 0x0200_503b, Ext::M, RV64),
    ext("remw",  R, 0x0200_603b, Ext::M, RV64),
    ext("remuw", R, 0x0200_703b, Ext::M, RV64),

    // ---- A ----
    // `funct5` sits in bits 31:27, leaving 26 and 25 for the `.aq` / `.rl`
    // ordering bits the mnemonic suffix sets.
    ext("lr.w",       AmoLoad, 0x1000_202f, Ext::Zalrsc, 0),
    ext("sc.w",       Amo,     0x1800_202f, Ext::Zalrsc, 0),
    ext("amoswap.w",  Amo,     0x0800_202f, Ext::Zaamo, 0),
    ext("amoadd.w",   Amo,     0x0000_202f, Ext::Zaamo, 0),
    ext("amoxor.w",   Amo,     0x2000_202f, Ext::Zaamo, 0),
    ext("amoand.w",   Amo,     0x6000_202f, Ext::Zaamo, 0),
    ext("amoor.w",    Amo,     0x4000_202f, Ext::Zaamo, 0),
    ext("amomin.w",   Amo,     0x8000_202f, Ext::Zaamo, 0),
    ext("amomax.w",   Amo,     0xa000_202f, Ext::Zaamo, 0),
    ext("amominu.w",  Amo,     0xc000_202f, Ext::Zaamo, 0),
    ext("amomaxu.w",  Amo,     0xe000_202f, Ext::Zaamo, 0),
    ext("lr.d",      AmoLoad, 0x1000_302f, Ext::Zalrsc, RV64),
    ext("sc.d",      Amo,     0x1800_302f, Ext::Zalrsc, RV64),
    ext("amoswap.d", Amo,     0x0800_302f, Ext::Zaamo, RV64),
    ext("amoadd.d",  Amo,     0x0000_302f, Ext::Zaamo, RV64),
    ext("amoxor.d",  Amo,     0x2000_302f, Ext::Zaamo, RV64),
    ext("amoand.d",  Amo,     0x6000_302f, Ext::Zaamo, RV64),
    ext("amoor.d",   Amo,     0x4000_302f, Ext::Zaamo, RV64),
    ext("amomin.d",  Amo,     0x8000_302f, Ext::Zaamo, RV64),
    ext("amomax.d",  Amo,     0xa000_302f, Ext::Zaamo, RV64),
    ext("amominu.d", Amo,     0xc000_302f, Ext::Zaamo, RV64),
    ext("amomaxu.d", Amo,     0xe000_302f, Ext::Zaamo, RV64),

    // ---- F ----
    // The default rounding mode `dyn` is `funct3 = 7`, so it is part of the
    // base word and an explicit mode overwrites it.
    ext("flw",       FLoad, 0x0000_2007, Ext::F, 0),
    ext("fsw",       FStore, 0x0000_2027, Ext::F, 0),
    ext("fadd.s",    F3,    0x0000_7053, Ext::F, RM),
    ext("fsub.s",    F3,    0x0800_7053, Ext::F, RM),
    ext("fmul.s",    F3,    0x1000_7053, Ext::F, RM),
    ext("fdiv.s",    F3,    0x1800_7053, Ext::F, RM),
    ext("fsqrt.s",   F2,    0x5800_7053, Ext::F, RM),
    ext("fsgnj.s",   F3,    0x2000_0053, Ext::F, 0),
    ext("fsgnjn.s",  F3,    0x2000_1053, Ext::F, 0),
    ext("fsgnjx.s",  F3,    0x2000_2053, Ext::F, 0),
    ext("fmin.s",    F3,    0x2800_0053, Ext::F, 0),
    ext("fmax.s",    F3,    0x2800_1053, Ext::F, 0),
    ext("fmadd.s",   F4,    0x0000_7043, Ext::F, RM),
    ext("fmsub.s",   F4,    0x0000_7047, Ext::F, RM),
    ext("fnmsub.s",  F4,    0x0000_704b, Ext::F, RM),
    ext("fnmadd.s",  F4,    0x0000_704f, Ext::F, RM),
    ext("feq.s",     FCmp,  0xa000_2053, Ext::F, 0),
    ext("flt.s",     FCmp,  0xa000_1053, Ext::F, 0),
    ext("fle.s",     FCmp,  0xa000_0053, Ext::F, 0),
    ext("fclass.s",  FToX,  0xe000_1053, Ext::F, 0),
    ext("fmv.x.w",   FToX,  0xe000_0053, Ext::F, 0),
    ext("fmv.w.x",   XToF,  0xf000_0053, Ext::F, 0),
    ext("fcvt.w.s",  FToX,  0xc000_7053, Ext::F, RM),
    ext("fcvt.wu.s", FToX,  0xc010_7053, Ext::F, RM),
    ext("fcvt.s.w",  XToF,  0xd000_7053, Ext::F, RM),
    ext("fcvt.s.wu", XToF,  0xd010_7053, Ext::F, RM),
    ext("fcvt.l.s",  FToX,  0xc020_7053, Ext::F, RM | RV64),
    ext("fcvt.lu.s", FToX,  0xc030_7053, Ext::F, RM | RV64),
    ext("fcvt.s.l",  XToF,  0xd020_7053, Ext::F, RM | RV64),
    ext("fcvt.s.lu", XToF,  0xd030_7053, Ext::F, RM | RV64),

    // ---- D ----
    ext("fld",       FLoad,  0x0000_3007, Ext::D, 0),
    ext("fsd",       FStore, 0x0000_3027, Ext::D, 0),
    ext("fadd.d",    F3,    0x0200_7053, Ext::D, RM),
    ext("fsub.d",    F3,    0x0a00_7053, Ext::D, RM),
    ext("fmul.d",    F3,    0x1200_7053, Ext::D, RM),
    ext("fdiv.d",    F3,    0x1a00_7053, Ext::D, RM),
    ext("fsqrt.d",   F2,    0x5a00_7053, Ext::D, RM),
    ext("fsgnj.d",   F3,    0x2200_0053, Ext::D, 0),
    ext("fsgnjn.d",  F3,    0x2200_1053, Ext::D, 0),
    ext("fsgnjx.d",  F3,    0x2200_2053, Ext::D, 0),
    ext("fmin.d",    F3,    0x2a00_0053, Ext::D, 0),
    ext("fmax.d",    F3,    0x2a00_1053, Ext::D, 0),
    ext("fmadd.d",   F4,    0x0200_7043, Ext::D, RM),
    ext("fmsub.d",   F4,    0x0200_7047, Ext::D, RM),
    ext("fnmsub.d",  F4,    0x0200_704b, Ext::D, RM),
    ext("fnmadd.d",  F4,    0x0200_704f, Ext::D, RM),
    ext("feq.d",     FCmp,  0xa200_2053, Ext::D, 0),
    ext("flt.d",     FCmp,  0xa200_1053, Ext::D, 0),
    ext("fle.d",     FCmp,  0xa200_0053, Ext::D, 0),
    ext("fclass.d",  FToX,  0xe200_1053, Ext::D, 0),
    ext("fcvt.s.d",  F2,    0x4010_7053, Ext::D, RM),
    ext("fcvt.d.s",  F2,    0x4200_0053, Ext::D, 0),
    ext("fcvt.w.d",  FToX,  0xc200_7053, Ext::D, RM),
    ext("fcvt.wu.d", FToX,  0xc210_7053, Ext::D, RM),
    ext("fcvt.d.w",  XToF,  0xd200_0053, Ext::D, 0),
    ext("fcvt.d.wu", XToF,  0xd210_0053, Ext::D, 0),
    ext("fcvt.l.d",  FToX,  0xc220_7053, Ext::D, RM | RV64),
    ext("fcvt.lu.d", FToX,  0xc230_7053, Ext::D, RM | RV64),
    ext("fcvt.d.l",  XToF,  0xd220_7053, Ext::D, RM | RV64),
    ext("fcvt.d.lu", XToF,  0xd230_7053, Ext::D, RM | RV64),
    ext("fmv.x.d",   FToX,  0xe200_0053, Ext::D, RV64),
    ext("fmv.d.x",   XToF,  0xf200_0053, Ext::D, RV64),

    // ---- Zicsr ----
    ext("csrrw",  Csr,  0x0000_1073, Ext::Zicsr, 0),
    ext("csrrs",  Csr,  0x0000_2073, Ext::Zicsr, 0),
    ext("csrrc",  Csr,  0x0000_3073, Ext::Zicsr, 0),
    ext("csrrwi", CsrI, 0x0000_5073, Ext::Zicsr, 0),
    ext("csrrsi", CsrI, 0x0000_6073, Ext::Zicsr, 0),
    ext("csrrci", CsrI, 0x0000_7073, Ext::Zicsr, 0),
];

/// A handful of scalar forms put different fixed bits into the same
/// spelling for RV32 and RV64. Fall back to the other width for an
/// instruction-specific diagnostic if the mnemonic exists only there.
pub fn lookup(name: &str, xlen: u8) -> Option<&'static Def> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    type Index = HashMap<&'static str, [Option<&'static Def>; 2]>;
    static INDEX: OnceLock<Index> = OnceLock::new();
    let by_name = INDEX.get_or_init(|| {
        let mut index = Index::new();
        for def in TABLE.iter().chain(scalar_data::SCALAR) {
            let slots = index.entry(def.name).or_default();
            for (slot, exclude) in slots.iter_mut().zip([RV64, RV32]) {
                if def.flags & exclude == 0 {
                    debug_assert!(slot.is_none(), "duplicate instruction `{}`", def.name);
                    *slot = Some(def);
                }
            }
        }
        index
    });
    let both = by_name.get(deprecated(name))?;
    let at = usize::from(xlen == 64);
    both[at].or(both[1 - at])
}

/// Spellings binutils still reads for source written before an instruction
/// was renamed. They are `INSN_ALIAS` rows of the same encoding in
/// `opcodes/riscv-opc.c`, and llvm-mc takes them too.
fn deprecated(name: &str) -> &str {
    match name {
        "scall" => "ecall",
        "sbreak" => "ebreak",
        "fmv.s.x" => "fmv.w.x",
        "fmv.x.s" => "fmv.x.w",
        other => other,
    }
}

/// The immediate form a three-operand mnemonic names when its last operand
/// is written as a value rather than a register: `and a0, a1, 4` is `andi`,
/// `csrrs a0, frm, 3` is `csrrsi`.
///
/// These are aliases in `opcodes/riscv-opc.c` — one mnemonic with a second
/// row whose operand string ends in an immediate — rather than instructions
/// of their own, which is why they are resolved here and not in the table.
pub fn immediate_alias(name: &str) -> Option<&'static str> {
    Some(match name {
        "add" => "addi",
        "and" => "andi",
        "or" => "ori",
        "xor" => "xori",
        "sll" => "slli",
        "srl" => "srli",
        "sra" => "srai",
        "slt" => "slti",
        "sltu" => "sltiu",
        "addw" => "addiw",
        "sllw" => "slliw",
        "srlw" => "srliw",
        "sraw" => "sraiw",
        "ror" => "rori",
        "rorw" => "roriw",
        "bset" => "bseti",
        "bclr" => "bclri",
        "binv" => "binvi",
        "bext" => "bexti",
        "csrrw" => "csrrwi",
        "csrrs" => "csrrsi",
        "csrrc" => "csrrci",
        _ => return None,
    })
}

/// Rounding-mode names, in `funct3` order. `dyn` reads the mode out of `fcsr`.
pub fn rounding_mode(name: &str) -> Option<u32> {
    Some(match name {
        "rne" => 0,
        "rtz" => 1,
        "rdn" => 2,
        "rup" => 3,
        "rmm" => 4,
        "dyn" => 7,
        _ => return None,
    })
}

/// The `iorw` letters of a `fence` operand, as a four-bit set.
pub fn fence_set(text: &str) -> Option<u32> {
    let mut bits = 0;
    for c in text.chars() {
        bits |= match c {
            'i' => 8,
            'o' => 4,
            'r' => 2,
            'w' => 1,
            _ => return None,
        };
    }
    Some(bits)
}

/// The control and status registers that have a name in common use. Anything
/// else can still be named by number.
#[rustfmt::skip]
pub fn csr(name: &str) -> Option<u32> {
    Some(match name {
        "fflags" => 0x001, "frm" => 0x002, "fcsr" => 0x003,
        "cycle" => 0xc00, "time" => 0xc01, "instret" => 0xc02,
        "sstatus" => 0x100, "sie" => 0x104, "stvec" => 0x105,
        "scounteren" => 0x106, "sscratch" => 0x140, "sepc" => 0x141,
        "scause" => 0x142, "stval" => 0x143, "sip" => 0x144, "satp" => 0x180,
        "mstatus" => 0x300, "misa" => 0x301, "medeleg" => 0x302,
        "mideleg" => 0x303, "mie" => 0x304, "mtvec" => 0x305,
        "mcounteren" => 0x306, "mscratch" => 0x340, "mepc" => 0x341,
        "mcause" => 0x342, "mtval" => 0x343, "mip" => 0x344,
        "mvendorid" => 0xf11, "marchid" => 0xf12, "mimpid" => 0xf13,
        "mhartid" => 0xf14,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_mnemonic_is_defined_twice() {
        let mut names: Vec<&str> = TABLE.iter().map(|d| d.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(before, names.len(), "duplicate mnemonic in the table");
    }

    #[test]
    fn every_base_word_has_a_plausible_opcode() {
        for def in TABLE.iter().chain(scalar_data::SCALAR) {
            // The low two bits of a 32-bit instruction are always set; a base
            // word with them clear means a typo in the opcode column.
            assert_eq!(def.base & 3, 3, "`{}` has a compressed opcode", def.name);
        }
    }
}
