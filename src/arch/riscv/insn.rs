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
    /// A single destination register.
    Rd,
    /// `rd, rs1, rs2, bs` with the byte index at bits 31:30.
    ByteSelect,
    /// `rd, rs1, rnum` with a round number in 0..=10.
    RoundNumber,
    /// SFENCE.VMA and HFENCE.* take zero, one or two source registers.
    TranslationFence,
    /// SINVAL.VMA and HINVAL.* require both source registers.
    Invalidate,
    /// Guest memory transfers with a zero displacement.
    GuestLoad,
    GuestStore,
    /// LPAD has an unsigned 20-bit label or a high relocation.
    LandingPad,
    /// Shadow stack operations name a link register, x1 or x5.
    ShadowPush,
    ShadowPop,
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
    /// Compare with the sources in reverse order (fgt, fge).
    FCmpRev,
    /// `rd, frs1`
    FToX,
    /// `rd, frs1, rtz`
    FCvtMod,
    /// Sign injection using one register in both source fields.
    FSign,
    /// `frd, literal`
    FImm,
    /// `frd, rs1, rs2`
    XPairToF,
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
/// A Z*inx extension supplies the integer-register form.
const INX: u8 = 1 << 3;

pub struct Def {
    pub name: &'static str,
    pub kind: Kind,
    pub base: u32,
    pub flags: u8,
    pub(super) extension: Option<Ext>,
    alternative: Option<Ext>,
    additional: Option<Ext>,
}

impl Def {
    /// Shared instructions can be provided by either extension.
    pub(super) fn requirement(&self, state: &crate::arch::ArchState) -> Option<Ext> {
        if self
            .alternative
            .is_some_and(|other| super::isa::has(state, other))
        {
            None
        } else {
            self.extension.map(|e| self.bank(state, e))
        }
    }

    pub(super) fn additional(&self, state: &crate::arch::ArchState) -> Option<Ext> {
        self.additional.map(|e| self.bank(state, e))
    }

    /// Zfinx and the F register file are mutually exclusive. Keep the
    /// ordinary and integer-register forms on the same instruction row.
    fn bank(&self, state: &crate::arch::ArchState, ext: Ext) -> Ext {
        use Ext::*;
        if self.kind == FImm && ext == Zfh && super::isa::has(state, Zvfh) {
            return Zvfh;
        }
        if self.flags & INX == 0 || !super::isa::has(state, Zfinx) {
            return ext;
        }
        match ext {
            F => Zfinx,
            D => Zdinx,
            Q => Zqinx,
            Zfh => Zhinx,
            Zfhmin => Zhinxmin,
            _ => ext,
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
        alternative: None,
        additional: None,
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
        flags,
        extension: Some(extension),
        ..d(name, kind, base)
    }
}

const fn either(def: Def, other: Ext) -> Def {
    Def {
        alternative: Some(other),
        ..def
    }
}

const fn both(def: Def, other: Ext) -> Def {
    Def {
        additional: Some(other),
        ..def
    }
}

const fn fp(
    name: &'static str,
    kind: Kind,
    base: u32,
    extension: Ext,
    additional: Option<Ext>,
    flags: u8,
) -> Def {
    Def {
        additional,
        ..ext(name, kind, base, extension, flags)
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
    // Retained for the older privileged ISA revisions, as in GNU as.
    d("uret",   Nullary, 0x0020_0073),
    d("hret",   Nullary, 0x2020_0073),
    d("sfence.vma", TranslationFence, 0x1200_0073),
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

    // Generated by tools/tables/riscv-float.py from binutils 2.47.
    fp("fabs.d", FSign, 0x2200_2053, Ext::D, None, INX),
    fp("fabs.h", FSign, 0x2400_2053, Ext::Zfh, None, INX),
    fp("fabs.q", FSign, 0x2600_2053, Ext::Q, None, INX),
    fp("fabs.s", FSign, 0x2000_2053, Ext::F, None, INX),
    fp("fadd.d", F3, 0x0200_7053, Ext::D, None, INX | RM),
    fp("fadd.h", F3, 0x0400_7053, Ext::Zfh, None, INX | RM),
    fp("fadd.q", F3, 0x0600_7053, Ext::Q, None, INX | RM),
    fp("fadd.s", F3, 0x0000_7053, Ext::F, None, INX | RM),
    fp("fclass.d", FToX, 0xe200_1053, Ext::D, None, INX),
    fp("fclass.h", FToX, 0xe400_1053, Ext::Zfh, None, INX),
    fp("fclass.q", FToX, 0xe600_1053, Ext::Q, None, INX),
    fp("fclass.s", FToX, 0xe000_1053, Ext::F, None, INX),
    fp("fcvt.bf16.s", F2, 0x4480_7053, Ext::Zfbfmin, None, RM),
    fp("fcvt.d.h", F2, 0x4220_0053, Ext::Zfhmin, Some(Ext::D), INX | RM),
    fp("fcvt.d.l", XToF, 0xd220_7053, Ext::D, None, RV64 | INX | RM),
    fp("fcvt.d.lu", XToF, 0xd230_7053, Ext::D, None, RV64 | INX | RM),
    fp("fcvt.d.q", F2, 0x4230_7053, Ext::Q, None, INX | RM),
    fp("fcvt.d.s", F2, 0x4200_0053, Ext::D, None, INX | RM),
    fp("fcvt.d.w", XToF, 0xd200_0053, Ext::D, None, INX | RM),
    fp("fcvt.d.wu", XToF, 0xd210_0053, Ext::D, None, INX | RM),
    fp("fcvt.h.d", F2, 0x4410_7053, Ext::Zfhmin, Some(Ext::D), INX | RM),
    fp("fcvt.h.l", XToF, 0xd420_7053, Ext::Zfh, None, RV64 | INX | RM),
    fp("fcvt.h.lu", XToF, 0xd430_7053, Ext::Zfh, None, RV64 | INX | RM),
    fp("fcvt.h.q", F2, 0x4430_7053, Ext::Zfhmin, Some(Ext::Q), INX | RM),
    fp("fcvt.h.s", F2, 0x4400_7053, Ext::Zfhmin, None, INX | RM),
    fp("fcvt.h.w", XToF, 0xd400_7053, Ext::Zfh, None, INX | RM),
    fp("fcvt.h.wu", XToF, 0xd410_7053, Ext::Zfh, None, INX | RM),
    fp("fcvt.l.d", FToX, 0xc220_7053, Ext::D, None, RV64 | INX | RM),
    fp("fcvt.l.h", FToX, 0xc420_7053, Ext::Zfh, None, RV64 | INX | RM),
    fp("fcvt.l.q", FToX, 0xc620_7053, Ext::Q, None, RV64 | INX | RM),
    fp("fcvt.l.s", FToX, 0xc020_7053, Ext::F, None, RV64 | INX | RM),
    fp("fcvt.lu.d", FToX, 0xc230_7053, Ext::D, None, RV64 | INX | RM),
    fp("fcvt.lu.h", FToX, 0xc430_7053, Ext::Zfh, None, RV64 | INX | RM),
    fp("fcvt.lu.q", FToX, 0xc630_7053, Ext::Q, None, RV64 | INX | RM),
    fp("fcvt.lu.s", FToX, 0xc030_7053, Ext::F, None, RV64 | INX | RM),
    fp("fcvt.q.d", F2, 0x4610_0053, Ext::Q, None, INX | RM),
    fp("fcvt.q.h", F2, 0x4620_0053, Ext::Zfhmin, Some(Ext::Q), INX | RM),
    fp("fcvt.q.l", XToF, 0xd620_0053, Ext::Q, None, RV64 | INX | RM),
    fp("fcvt.q.lu", XToF, 0xd630_0053, Ext::Q, None, RV64 | INX | RM),
    fp("fcvt.q.s", F2, 0x4600_0053, Ext::Q, None, INX | RM),
    fp("fcvt.q.w", XToF, 0xd600_0053, Ext::Q, None, INX | RM),
    fp("fcvt.q.wu", XToF, 0xd610_0053, Ext::Q, None, INX | RM),
    fp("fcvt.s.bf16", F2, 0x4060_0053, Ext::Zfbfmin, None, RM),
    fp("fcvt.s.d", F2, 0x4010_7053, Ext::D, None, INX | RM),
    fp("fcvt.s.h", F2, 0x4020_0053, Ext::Zfhmin, None, INX | RM),
    fp("fcvt.s.l", XToF, 0xd020_7053, Ext::F, None, RV64 | INX | RM),
    fp("fcvt.s.lu", XToF, 0xd030_7053, Ext::F, None, RV64 | INX | RM),
    fp("fcvt.s.q", F2, 0x4030_7053, Ext::Q, None, INX | RM),
    fp("fcvt.s.w", XToF, 0xd000_7053, Ext::F, None, INX | RM),
    fp("fcvt.s.wu", XToF, 0xd010_7053, Ext::F, None, INX | RM),
    fp("fcvt.w.d", FToX, 0xc200_7053, Ext::D, None, INX | RM),
    fp("fcvt.w.h", FToX, 0xc400_7053, Ext::Zfh, None, INX | RM),
    fp("fcvt.w.q", FToX, 0xc600_7053, Ext::Q, None, INX | RM),
    fp("fcvt.w.s", FToX, 0xc000_7053, Ext::F, None, INX | RM),
    fp("fcvt.wu.d", FToX, 0xc210_7053, Ext::D, None, INX | RM),
    fp("fcvt.wu.h", FToX, 0xc410_7053, Ext::Zfh, None, INX | RM),
    fp("fcvt.wu.q", FToX, 0xc610_7053, Ext::Q, None, INX | RM),
    fp("fcvt.wu.s", FToX, 0xc010_7053, Ext::F, None, INX | RM),
    fp("fcvtmod.w.d", FCvtMod, 0xc280_1053, Ext::D, Some(Ext::Zfa), 0),
    fp("fdiv.d", F3, 0x1a00_7053, Ext::D, None, INX | RM),
    fp("fdiv.h", F3, 0x1c00_7053, Ext::Zfh, None, INX | RM),
    fp("fdiv.q", F3, 0x1e00_7053, Ext::Q, None, INX | RM),
    fp("fdiv.s", F3, 0x1800_7053, Ext::F, None, INX | RM),
    fp("feq.d", FCmp, 0xa200_2053, Ext::D, None, INX),
    fp("feq.h", FCmp, 0xa400_2053, Ext::Zfh, None, INX),
    fp("feq.q", FCmp, 0xa600_2053, Ext::Q, None, INX),
    fp("feq.s", FCmp, 0xa000_2053, Ext::F, None, INX),
    fp("fge.d", FCmpRev, 0xa200_0053, Ext::D, None, INX),
    fp("fge.h", FCmpRev, 0xa400_0053, Ext::Zfh, None, INX),
    fp("fge.q", FCmpRev, 0xa600_0053, Ext::Q, None, INX),
    fp("fge.s", FCmpRev, 0xa000_0053, Ext::F, None, INX),
    fp("fgeq.d", FCmpRev, 0xa200_4053, Ext::D, Some(Ext::Zfa), 0),
    fp("fgeq.h", FCmpRev, 0xa400_4053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fgeq.q", FCmpRev, 0xa600_4053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fgeq.s", FCmpRev, 0xa000_4053, Ext::Zfa, None, 0),
    fp("fgt.d", FCmpRev, 0xa200_1053, Ext::D, None, INX),
    fp("fgt.h", FCmpRev, 0xa400_1053, Ext::Zfh, None, INX),
    fp("fgt.q", FCmpRev, 0xa600_1053, Ext::Q, None, INX),
    fp("fgt.s", FCmpRev, 0xa000_1053, Ext::F, None, INX),
    fp("fgtq.d", FCmpRev, 0xa200_5053, Ext::D, Some(Ext::Zfa), 0),
    fp("fgtq.h", FCmpRev, 0xa400_5053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fgtq.q", FCmpRev, 0xa600_5053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fgtq.s", FCmpRev, 0xa000_5053, Ext::Zfa, None, 0),
    fp("fld", FLoad, 0x0000_3007, Ext::D, None, 0),
    fp("fle.d", FCmp, 0xa200_0053, Ext::D, None, INX),
    fp("fle.h", FCmp, 0xa400_0053, Ext::Zfh, None, INX),
    fp("fle.q", FCmp, 0xa600_0053, Ext::Q, None, INX),
    fp("fle.s", FCmp, 0xa000_0053, Ext::F, None, INX),
    fp("fleq.d", FCmp, 0xa200_4053, Ext::D, Some(Ext::Zfa), 0),
    fp("fleq.h", FCmp, 0xa400_4053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fleq.q", FCmp, 0xa600_4053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fleq.s", FCmp, 0xa000_4053, Ext::Zfa, None, 0),
    fp("flh", FLoad, 0x0000_1007, Ext::Zfhmin, None, 0),
    fp("fli.d", FImm, 0xf210_0053, Ext::D, Some(Ext::Zfa), 0),
    fp("fli.h", FImm, 0xf410_0053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fli.q", FImm, 0xf610_0053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fli.s", FImm, 0xf010_0053, Ext::Zfa, None, 0),
    fp("flq", FLoad, 0x0000_4007, Ext::Q, None, 0),
    fp("flt.d", FCmp, 0xa200_1053, Ext::D, None, INX),
    fp("flt.h", FCmp, 0xa400_1053, Ext::Zfh, None, INX),
    fp("flt.q", FCmp, 0xa600_1053, Ext::Q, None, INX),
    fp("flt.s", FCmp, 0xa000_1053, Ext::F, None, INX),
    fp("fltq.d", FCmp, 0xa200_5053, Ext::D, Some(Ext::Zfa), 0),
    fp("fltq.h", FCmp, 0xa400_5053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fltq.q", FCmp, 0xa600_5053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fltq.s", FCmp, 0xa000_5053, Ext::Zfa, None, 0),
    fp("flw", FLoad, 0x0000_2007, Ext::F, None, 0),
    fp("fmadd.d", F4, 0x0200_7043, Ext::D, None, INX | RM),
    fp("fmadd.h", F4, 0x0400_7043, Ext::Zfh, None, INX | RM),
    fp("fmadd.q", F4, 0x0600_7043, Ext::Q, None, INX | RM),
    fp("fmadd.s", F4, 0x0000_7043, Ext::F, None, INX | RM),
    fp("fmax.d", F3, 0x2a00_1053, Ext::D, None, INX),
    fp("fmax.h", F3, 0x2c00_1053, Ext::Zfh, None, INX),
    fp("fmax.q", F3, 0x2e00_1053, Ext::Q, None, INX),
    fp("fmax.s", F3, 0x2800_1053, Ext::F, None, INX),
    fp("fmaxm.d", F3, 0x2a00_3053, Ext::D, Some(Ext::Zfa), 0),
    fp("fmaxm.h", F3, 0x2c00_3053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fmaxm.q", F3, 0x2e00_3053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fmaxm.s", F3, 0x2800_3053, Ext::Zfa, None, 0),
    fp("fmin.d", F3, 0x2a00_0053, Ext::D, None, INX),
    fp("fmin.h", F3, 0x2c00_0053, Ext::Zfh, None, INX),
    fp("fmin.q", F3, 0x2e00_0053, Ext::Q, None, INX),
    fp("fmin.s", F3, 0x2800_0053, Ext::F, None, INX),
    fp("fminm.d", F3, 0x2a00_2053, Ext::D, Some(Ext::Zfa), 0),
    fp("fminm.h", F3, 0x2c00_2053, Ext::Zfh, Some(Ext::Zfa), 0),
    fp("fminm.q", F3, 0x2e00_2053, Ext::Q, Some(Ext::Zfa), 0),
    fp("fminm.s", F3, 0x2800_2053, Ext::Zfa, None, 0),
    fp("fmsub.d", F4, 0x0200_7047, Ext::D, None, INX | RM),
    fp("fmsub.h", F4, 0x0400_7047, Ext::Zfh, None, INX | RM),
    fp("fmsub.q", F4, 0x0600_7047, Ext::Q, None, INX | RM),
    fp("fmsub.s", F4, 0x0000_7047, Ext::F, None, INX | RM),
    fp("fmul.d", F3, 0x1200_7053, Ext::D, None, INX | RM),
    fp("fmul.h", F3, 0x1400_7053, Ext::Zfh, None, INX | RM),
    fp("fmul.q", F3, 0x1600_7053, Ext::Q, None, INX | RM),
    fp("fmul.s", F3, 0x1000_7053, Ext::F, None, INX | RM),
    fp("fmv.d", FSign, 0x2200_0053, Ext::D, None, INX),
    fp("fmv.d.x", XToF, 0xf200_0053, Ext::D, None, RV64),
    fp("fmv.h", FSign, 0x2400_0053, Ext::Zfh, None, INX),
    fp("fmv.h.x", XToF, 0xf400_0053, Ext::Zfhmin, None, 0),
    fp("fmv.q", FSign, 0x2600_0053, Ext::Q, None, INX),
    fp("fmv.s", FSign, 0x2000_0053, Ext::F, None, INX),
    fp("fmv.w.x", XToF, 0xf000_0053, Ext::F, None, 0),
    fp("fmv.x.d", FToX, 0xe200_0053, Ext::D, None, RV64),
    fp("fmv.x.h", FToX, 0xe400_0053, Ext::Zfhmin, None, 0),
    fp("fmv.x.w", FToX, 0xe000_0053, Ext::F, None, 0),
    fp("fmvh.x.d", FToX, 0xe210_0053, Ext::D, Some(Ext::Zfa), RV32),
    fp("fmvh.x.q", FToX, 0xe610_0053, Ext::Q, Some(Ext::Zfa), RV64),
    fp("fmvp.d.x", XPairToF, 0xb200_0053, Ext::D, Some(Ext::Zfa), RV32),
    fp("fmvp.q.x", XPairToF, 0xb600_0053, Ext::Q, Some(Ext::Zfa), RV64),
    fp("fneg.d", FSign, 0x2200_1053, Ext::D, None, INX),
    fp("fneg.h", FSign, 0x2400_1053, Ext::Zfh, None, INX),
    fp("fneg.q", FSign, 0x2600_1053, Ext::Q, None, INX),
    fp("fneg.s", FSign, 0x2000_1053, Ext::F, None, INX),
    fp("fnmadd.d", F4, 0x0200_704f, Ext::D, None, INX | RM),
    fp("fnmadd.h", F4, 0x0400_704f, Ext::Zfh, None, INX | RM),
    fp("fnmadd.q", F4, 0x0600_704f, Ext::Q, None, INX | RM),
    fp("fnmadd.s", F4, 0x0000_704f, Ext::F, None, INX | RM),
    fp("fnmsub.d", F4, 0x0200_704b, Ext::D, None, INX | RM),
    fp("fnmsub.h", F4, 0x0400_704b, Ext::Zfh, None, INX | RM),
    fp("fnmsub.q", F4, 0x0600_704b, Ext::Q, None, INX | RM),
    fp("fnmsub.s", F4, 0x0000_704b, Ext::F, None, INX | RM),
    fp("fround.d", F2, 0x4240_7053, Ext::D, Some(Ext::Zfa), RM),
    fp("fround.h", F2, 0x4440_7053, Ext::Zfh, Some(Ext::Zfa), RM),
    fp("fround.q", F2, 0x4640_7053, Ext::Q, Some(Ext::Zfa), RM),
    fp("fround.s", F2, 0x4040_7053, Ext::Zfa, None, RM),
    fp("froundnx.d", F2, 0x4250_7053, Ext::D, Some(Ext::Zfa), RM),
    fp("froundnx.h", F2, 0x4450_7053, Ext::Zfh, Some(Ext::Zfa), RM),
    fp("froundnx.q", F2, 0x4650_7053, Ext::Q, Some(Ext::Zfa), RM),
    fp("froundnx.s", F2, 0x4050_7053, Ext::Zfa, None, RM),
    fp("fsd", FStore, 0x0000_3027, Ext::D, None, 0),
    fp("fsgnj.d", F3, 0x2200_0053, Ext::D, None, INX),
    fp("fsgnj.h", F3, 0x2400_0053, Ext::Zfh, None, INX),
    fp("fsgnj.q", F3, 0x2600_0053, Ext::Q, None, INX),
    fp("fsgnj.s", F3, 0x2000_0053, Ext::F, None, INX),
    fp("fsgnjn.d", F3, 0x2200_1053, Ext::D, None, INX),
    fp("fsgnjn.h", F3, 0x2400_1053, Ext::Zfh, None, INX),
    fp("fsgnjn.q", F3, 0x2600_1053, Ext::Q, None, INX),
    fp("fsgnjn.s", F3, 0x2000_1053, Ext::F, None, INX),
    fp("fsgnjx.d", F3, 0x2200_2053, Ext::D, None, INX),
    fp("fsgnjx.h", F3, 0x2400_2053, Ext::Zfh, None, INX),
    fp("fsgnjx.q", F3, 0x2600_2053, Ext::Q, None, INX),
    fp("fsgnjx.s", F3, 0x2000_2053, Ext::F, None, INX),
    fp("fsh", FStore, 0x0000_1027, Ext::Zfhmin, None, 0),
    fp("fsq", FStore, 0x0000_4027, Ext::Q, None, 0),
    fp("fsqrt.d", F2, 0x5a00_7053, Ext::D, None, INX | RM),
    fp("fsqrt.h", F2, 0x5c00_7053, Ext::Zfh, None, INX | RM),
    fp("fsqrt.q", F2, 0x5e00_7053, Ext::Q, None, INX | RM),
    fp("fsqrt.s", F2, 0x5800_7053, Ext::F, None, INX | RM),
    fp("fsub.d", F3, 0x0a00_7053, Ext::D, None, INX | RM),
    fp("fsub.h", F3, 0x0c00_7053, Ext::Zfh, None, INX | RM),
    fp("fsub.q", F3, 0x0e00_7053, Ext::Q, None, INX | RM),
    fp("fsub.s", F3, 0x0800_7053, Ext::F, None, INX | RM),
    fp("fsw", FStore, 0x0000_2027, Ext::F, None, 0),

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
