//! Explicit C, Zcb and Zcmop mnemonics. Reuse the compression pass's
//! field encoders while enforcing the operand limits of the selected
//! form, including the hint encodings a compressor would never choose.

use super::*;
use crate::arch::riscv::asm::Asm;
use crate::arch::riscv::encode::Insn;
use crate::arch::riscv::isa_data::Ext;
use crate::arch::riscv::operand::Operands;
use crate::arch::riscv::reg;

fn compact(a: &mut Asm<'_, '_>, reg: Reg) -> Option<Reg> {
    if !reg.is_popular() {
        a.error(
            a.span,
            "this compressed operand needs a register numbered 8 through 15",
        );
        return None;
    }
    Some(reg)
}

fn nonzero(a: &mut Asm<'_, '_>, reg: Reg) -> Option<Reg> {
    if reg == reg::ZERO {
        a.error(a.span, "this compressed operand cannot use x0");
        return None;
    }
    Some(reg)
}

fn sp(a: &mut Asm<'_, '_>, reg: Reg) -> Option<()> {
    if reg != Reg::x(2) {
        a.error(a.span, "this compressed operand must be sp (x2)");
        return None;
    }
    Some(())
}

fn width(a: &mut Asm<'_, '_>, bits: u8, name: &str) -> Option<()> {
    if bits != a.xlen {
        a.error(a.span, format!("`c.{name}` requires RV{bits}"));
        return None;
    }
    Some(())
}

fn immediate(
    a: &mut Asm<'_, '_>,
    ops: &Operands<'_>,
    index: usize,
    lo: i64,
    hi: i64,
) -> Option<i64> {
    let imm = ops.imm(a.cx, index)?;
    a.constant(&imm, lo, hi, "a compressed immediate")
}

pub(crate) fn encode(a: &mut Asm<'_, '_>, name: &str, ops: &Operands<'_>) -> Option<()> {
    a.require(Ext::Zca, name)?;
    let word = match name {
        "ebreak" | "unimp" => {
            ops.arity(a.cx, name, &[0])?;
            if name == "ebreak" { C_EBREAK } else { C_UNIMP }
        }
        "nop" => {
            ops.arity(a.cx, name, &[0, 1])?;
            if ops.is_empty() {
                C_NOP
            } else {
                let imm = immediate(a, ops, 0, -32, 31)?;
                if imm == 0 {
                    a.error(a.span, "an explicit C.NOP hint must be nonzero");
                    return None;
                }
                ci(0, 1, 0, imm)
            }
        }
        "j" | "jal" => {
            ops.arity(a.cx, name, &[1])?;
            let rd = if name == "jal" {
                width(a, 32, name)?;
                reg::RA
            } else {
                reg::ZERO
            };
            let target = ops.imm(a.cx, 0)?;
            return a.jal(rd, &target);
        }
        "beqz" | "bnez" => {
            ops.arity(a.cx, name, &[2])?;
            let rs = ops.xreg(a.cx, 0)?;
            compact(a, rs)?;
            let target = ops.imm(a.cx, 1)?;
            let base = if name == "beqz" { 0x0063 } else { 0x1063 };
            return a.branch(base, rs, reg::ZERO, &target);
        }
        "jr" | "jalr" => {
            ops.arity(a.cx, name, &[1])?;
            let rs = ops.xreg(a.cx, 0)?;
            cr(u32::from(name == "jalr"), nonzero(a, rs)?.bits(), 0)
        }
        "mv" | "add" => {
            ops.arity(a.cx, name, &[2])?;
            let rd = ops.xreg(a.cx, 0)?;
            let rs = ops.xreg(a.cx, 1)?;
            cr(u32::from(name == "add"), rd.bits(), nonzero(a, rs)?.bits())
        }
        "addi4spn" => {
            ops.arity(a.cx, name, &[3])?;
            let rd = ops.xreg(a.cx, 0)?;
            compact(a, rd)?;
            let base = ops.xreg(a.cx, 1)?;
            sp(a, base)?;
            let imm = immediate(a, ops, 2, 4, 1020)?;
            if imm % 4 != 0 {
                a.error(a.span, "C.ADDI4SPN needs a multiple of 4");
                return None;
            }
            ciw_addi4spn(rd.bits(), imm)
        }
        "addi16sp" => {
            ops.arity(a.cx, name, &[2])?;
            let rd = ops.xreg(a.cx, 0)?;
            sp(a, rd)?;
            let imm = immediate(a, ops, 1, -512, 496)?;
            if imm == 0 || imm % 16 != 0 {
                a.error(a.span, "C.ADDI16SP needs a nonzero multiple of 16");
                return None;
            }
            c_addi16sp(imm)
        }
        "lui" => {
            ops.arity(a.cx, name, &[2])?;
            let rd = ops.xreg(a.cx, 0)?;
            let imm = immediate(a, ops, 1, 1, 0xfffff)?;
            if rd == Reg::x(2) || (32..0xfffe0).contains(&imm) {
                a.error(a.span, "C.LUI needs a register other than sp and an immediate in 1..31 or 0xfffe0..0xfffff");
                return None;
            }
            c_lui(rd.bits(), imm as u32)
        }
        "li" | "addi" | "addiw" | "andi" => {
            ops.arity(a.cx, name, &[2])?;
            let rd = ops.xreg(a.cx, 0)?;
            let imm = immediate(a, ops, 1, -32, 31)?;
            match name {
                "li" => ci(2, 1, rd.bits(), imm),
                "addi" => ci(0, 1, rd.bits(), imm),
                "addiw" => {
                    width(a, 64, name)?;
                    ci(1, 1, nonzero(a, rd)?.bits(), imm)
                }
                _ => cb_alu(2, compact(a, rd)?.bits(), imm),
            }
        }
        "slli" | "srli" | "srai" | "slli64" | "srli64" | "srai64" => {
            let legacy = name.ends_with("64");
            ops.arity(a.cx, name, if legacy { &[1] } else { &[2] })?;
            let rd = ops.xreg(a.cx, 0)?;
            let imm = if legacy {
                0
            } else {
                immediate(a, ops, 1, 0, i64::from(a.xlen) - 1)?
            };
            if name.starts_with("slli") {
                ci(0, 2, rd.bits(), imm)
            } else {
                cb_alu(
                    u32::from(name.starts_with("srai")),
                    compact(a, rd)?.bits(),
                    imm,
                )
            }
        }
        "sub" | "xor" | "or" | "and" | "subw" | "addw" | "mul" => {
            ops.arity(a.cx, name, &[2])?;
            let rd = ops.xreg(a.cx, 0)?;
            let rs = ops.xreg(a.cx, 1)?;
            compact(a, rd)?;
            compact(a, rs)?;
            if name.ends_with('w') {
                width(a, 64, name)?;
            }
            let (hi, lo) = match name {
                "sub" => (0, 0),
                "xor" => (0, 1),
                "or" => (0, 2),
                "and" => (0, 3),
                "subw" => (1, 0),
                "addw" => (1, 1),
                _ => {
                    a.require(Ext::Zcb, name)?;
                    a.require(Ext::Zmmul, name)?;
                    (1, 2)
                }
            };
            ca(hi, lo, rd.bits(), rs.bits())
        }
        "not" | "zext.b" | "sext.b" | "zext.h" | "sext.h" | "zext.w" | "sext.w" => {
            ops.arity(a.cx, name, &[1])?;
            a.require(Ext::Zcb, name)?;
            let rd = ops.xreg(a.cx, 0)?;
            if name.ends_with(".w") {
                width(a, 64, name)?;
            }
            if name == "sext.w" {
                ci(1, 1, nonzero(a, rd)?.bits(), 0)
            } else {
                compact(a, rd)?;
                let code = match name {
                    "not" => 5,
                    "zext.b" => 0,
                    "zext.w" => {
                        a.require(Ext::Zba, name)?;
                        4
                    }
                    _ => {
                        a.require(Ext::Zbb, name)?;
                        match name {
                            "sext.b" => 1,
                            "zext.h" => 2,
                            _ => 3,
                        }
                    }
                };
                zcb_unary(code, rd.bits())
            }
        }
        "ntl.p1" | "ntl.pall" | "ntl.s1" | "ntl.all" => {
            ops.arity(a.cx, name, &[0])?;
            a.require(Ext::Zihintntl, name)?;
            let rs = match name {
                "ntl.p1" => 2,
                "ntl.pall" => 3,
                "ntl.s1" => 4,
                _ => 5,
            };
            cr(1, 0, rs)
        }
        "mop.1" | "mop.3" | "mop.5" | "mop.7" | "mop.9" | "mop.11" | "mop.13" | "mop.15" => {
            ops.arity(a.cx, name, &[0])?;
            a.require(Ext::Zcmop, name)?;
            let n: u16 = name[4..].parse().ok()?;
            0x6001 | (n << 7)
        }
        "sspush" | "sspopchk" => {
            ops.arity(a.cx, name, &[1])?;
            a.require(Ext::Zcmop, name)?;
            a.require(Ext::Zicfiss, name)?;
            let expected = if name == "sspush" { 1 } else { 5 };
            if ops.xreg(a.cx, 0)?.num != expected {
                a.error(a.span, format!("C.{name} requires x{expected}"));
                return None;
            }
            0x6001 | (u16::from(expected) << 7)
        }
        _ => memory(a, name, ops)?,
    };
    a.emit_fixed(Insn::short(word));
    Some(())
}

/// Validate the spelling before selecting the shared CL/CS/CI/CSS field
/// layout. A stack form uses sp and all 32 registers, whereas the other
/// memory forms use the three-bit register bank.
fn memory(a: &mut Asm<'_, '_>, name: &str, ops: &Operands<'_>) -> Option<u16> {
    let stack = name.ends_with("sp");
    let op = name.strip_suffix("sp").unwrap_or(name);
    let (base, size) = match op {
        "lw" => (2, 4),
        "sw" => (6, 4),
        "ld" | "sd" => {
            if !a.rv64() {
                a.require(Ext::Zclsd, name)?;
            }
            (if op == "ld" { 3 } else { 7 }, 8)
        }
        "fld" | "fsd" => {
            a.require(Ext::Zcd, name)?;
            (if op == "fld" { 1 } else { 5 }, 8)
        }
        "flw" | "fsw" => {
            a.require(Ext::Zcf, name)?;
            (if op == "flw" { 3 } else { 7 }, 4)
        }
        "lbu" | "lhu" | "lh" | "sb" | "sh" if !stack => {
            a.require(Ext::Zcb, name)?;
            match op {
                "lbu" => (0x8000, 1),
                "lhu" => (0x8400, 2),
                "lh" => (0x8440, 2),
                "sb" => (0x8800, 1),
                _ => (0x8c00, 2),
            }
        }
        _ => {
            a.error(a.span, format!("unknown instruction `c.{name}`"));
            return None;
        }
    };
    ops.arity(a.cx, name, &[2])?;
    let float = op.starts_with('f');
    let store = op.starts_with('s') || op.starts_with("fs");
    let reg = if float {
        ops.freg(a.cx, 0)?
    } else {
        ops.xreg(a.cx, 0)?
    };
    let address = ops.mem(a.cx, 1)?;
    if stack {
        sp(a, address.base)?;
        if !store {
            nonzero(a, reg)?;
        }
    } else {
        compact(a, address.base)?;
        compact(a, reg)?;
    }
    if size == 8 && !a.rv64() && !float && reg.num & 1 != 0 {
        a.error(
            a.span,
            "a Zclsd register pair must start at an even register",
        );
        return None;
    }
    let limit = if size < 4 {
        3
    } else if stack {
        size * 63
    } else {
        size * 31
    };
    let imm = if let Some(off) = address.off {
        a.constant(&off, 0, limit, "a compressed memory offset")?
    } else {
        0
    };
    if imm % size != 0 {
        a.error(address.span, format!("offset must be a multiple of {size}"));
        return None;
    }
    let rs = reg.bits();
    let rn = address.base.bits();
    Some(match (stack, size, store) {
        (true, 4, false) => c_lwsp(base, rs, imm),
        (true, 4, true) => c_swsp(base, rs, imm),
        (true, 8, false) => c_ldsp(base, rs, imm),
        (true, 8, true) => c_sdsp(base, rs, imm),
        (false, 4, _) => cl_word(base, rs, rn, imm, 0),
        (false, 8, _) => cl_double(base, rs, rn, imm, 0),
        _ => zcb_mem(base, rs, rn, imm),
    })
}
