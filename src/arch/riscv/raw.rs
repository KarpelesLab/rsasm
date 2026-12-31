//! GNU RISC-V `.insn`. Format names select fields. A 32-bit form
//! stays wide even if the equivalent instruction could
//! compress. Branches and symbolic immediates still use normal fixups.

use super::asm::Asm;
use super::encode::{self, Insn};
use super::isa_data::Ext;
use super::operand::Operands;
use super::reg::{self, Reg};
use crate::cursor::Cursor;
use crate::lexer::TokKind;
use crate::section::Variant;

pub(super) fn assemble(mut a: Asm<'_, '_>, mut cur: Cursor<'_>) -> Option<Vec<Variant>> {
    let format = cur.peek().ident().map(|n| a.cx.name(n).to_owned());
    let arity: &[usize] = match format.as_deref() {
        Some("r") => &[6, 7],
        Some("r4") => &[7],
        Some("i") => &[4, 5],
        Some("s" | "cr" | "ci" | "ciw" | "css" | "cl" | "cs" | "cb") => &[4],
        Some("u" | "j" | "uj" | "cj") => &[3],
        Some("b" | "sb" | "ca") => &[5],
        _ => return raw(&mut a, &Operands::parse(&cur, cur.remaining_span())),
    };
    let format = format?;
    cur.advance();
    let ops = Operands::parse(&cur, a.span);
    ops.arity(a.cx, &format!(".insn {format}"), arity)?;
    let short = format.starts_with('c');
    let op = opcode(&mut a, &ops, short)?;
    if short {
        a.require(Ext::Zca, ".insn")?;
        compressed(&mut a, &format, op, &ops)?;
    } else {
        a.rvc = false;
        full(&mut a, &format, op, &ops)?;
    }
    Some(a.finish())
}

/// The instruction length field in the first parcel, in bytes.
/// Binutils treats the reserved length encoding as a single parcel.
fn length(first: u16) -> usize {
    if first & 3 != 3 {
        2
    } else if first & 0x1f != 0x1f {
        4
    } else if first & 0x3f == 0x1f {
        6
    } else if first & 0x7f == 0x3f {
        8
    } else if first & 0x7000 != 0x7000 {
        10 + 2 * usize::from((first >> 12) & 7)
    } else {
        2
    }
}

/// A raw instruction may be 176 bits. Parse an oversized literal as
/// little-endian bytes without changing the assembler's expression width.
fn wide_literal(text: &str) -> Option<[u8; 22]> {
    let (radix, digits) = match text.get(..2).map(str::to_ascii_lowercase).as_deref() {
        Some("0x") => (16, &text[2..]),
        Some("0b") => (2, &text[2..]),
        Some("0o") => (8, &text[2..]),
        _ if text.starts_with('0') => (8, text),
        _ => (10, text),
    };
    if digits.bytes().all(|b| b == b'_') {
        return None;
    }
    let mut bytes = [0u8; 22];
    for c in digits.chars().filter(|c| *c != '_') {
        let mut carry = c.to_digit(radix)?;
        for byte in &mut bytes {
            carry += u32::from(*byte) * radix;
            *byte = carry as u8;
            carry >>= 8;
        }
        if carry != 0 {
            return None;
        }
    }
    Some(bytes)
}

fn raw(a: &mut Asm<'_, '_>, ops: &Operands<'_>) -> Option<Vec<Variant>> {
    ops.arity(a.cx, ".insn", &[1, 2])?;
    let width = if ops.len() == 2 {
        Some(field(a, ops, 0, 22, "instruction length")? as usize)
    } else {
        None
    };
    let i = ops.len() - 1;
    let bytes = if let Some([tok]) = ops.piece(i)
        && let TokKind::BadNumber(n) = tok.kind
    {
        let Some(bytes) = wide_literal(a.cx.name(n)) else {
            a.error(
                tok.span,
                "expected an instruction value of at most 176 bits",
            );
            return None;
        };
        bytes
    } else {
        let imm = ops.imm(a.cx, i)?;
        let value = a.constant(&imm, i64::MIN, i64::MAX, "an instruction value")?;
        let mut bytes = [0u8; 22];
        bytes[..8].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    let len = length(u16::from_le_bytes([bytes[0], bytes[1]]));
    if width.is_some_and(|w| w != len) || bytes[len..].iter().any(|&b| b != 0) {
        a.error(
            a.span,
            format!("value conflicts with instruction length of {len} bytes"),
        );
        return None;
    }
    Some(vec![Variant::new(bytes[..len].to_vec())])
}

fn field(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize, hi: i64, what: &str) -> Option<u32> {
    let imm = ops.imm(a.cx, i)?;
    Some(a.constant(&imm, 0, hi, what)? as u32)
}

fn opcode(a: &mut Asm<'_, '_>, ops: &Operands<'_>, short: bool) -> Option<u32> {
    // GNU opcode_name_list, including the vector crypto and custom slots.
    let word = match ops.piece(0) {
        Some([tok]) => tok.ident().map(|n| a.cx.name(n)),
        _ => None,
    };
    let value = match word {
        Some("C0") => 0,
        Some("C1") => 1,
        Some("C2") => 2,
        Some("LOAD") => 0x03,
        Some("LOAD_FP") => 0x07,
        Some("CUSTOM_0") => 0x0b,
        Some("MISC_MEM") => 0x0f,
        Some("OP_IMM") => 0x13,
        Some("AUIPC") => 0x17,
        Some("OP_IMM_32") => 0x1b,
        Some("STORE") => 0x23,
        Some("STORE_FP") => 0x27,
        Some("CUSTOM_1") => 0x2b,
        Some("AMO") => 0x2f,
        Some("OP") => 0x33,
        Some("LUI") => 0x37,
        Some("OP_32") => 0x3b,
        Some("MADD") => 0x43,
        Some("MSUB") => 0x47,
        Some("NMSUB") => 0x4b,
        Some("NMADD") => 0x4f,
        Some("OP_FP") => 0x53,
        Some("OP_V") => 0x57,
        Some("CUSTOM_2") => 0x5b,
        Some("BRANCH") => 0x63,
        Some("JALR") => 0x67,
        Some("JAL") => 0x6f,
        Some("SYSTEM") => 0x73,
        Some("OP_VE") => 0x77,
        Some("CUSTOM_3") => 0x7b,
        _ => field(a, ops, 0, 127, "opcode")?,
    };
    if short && value > 2 || !short && value & 3 != 3 {
        a.error(
            ops.piece_span(0),
            "opcode does not match the instruction format",
        );
        return None;
    }
    Some(value)
}

fn register(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize, short: bool) -> Option<Reg> {
    if let Some(r) = ops.word(a.cx, i).as_deref().and_then(reg::lookup)
        && !r.is_x()
    {
        a.require(if short { Ext::Zcf } else { Ext::F }, ".insn")?;
        ops.freg(a.cx, i)
    } else {
        ops.xreg(a.cx, i)
    }
}

fn full(a: &mut Asm<'_, '_>, format: &str, op: u32, ops: &Operands<'_>) -> Option<()> {
    let base = if matches!(format, "u" | "j" | "uj") {
        op
    } else {
        op | field(a, ops, 1, 7, "funct3")? << 12
    };
    let reg = |a: &mut Asm<'_, '_>, i| register(a, ops, i, false);
    let insn = match format {
        "r" | "r4" => {
            let f = if ops.len() == 7 {
                field(a, ops, 2, 3, "funct2")? << 25 | reg(a, 6)?.bits() << 27
            } else {
                field(a, ops, 2, 127, "funct7")? << 25
            };
            Insn::full(
                base | f
                    | reg(a, 3)?.bits() << 7
                    | reg(a, 4)?.bits() << 15
                    | reg(a, 5)?.bits() << 20,
            )
        }
        "i" | "s" => {
            let store = format == "s";
            let data = reg(a, 2)?.bits();
            let (rs1, offset) = if ops.len() == 5 {
                (reg(a, 3)?, Some(ops.imm(a.cx, 4)?))
            } else {
                let mem = ops.mem(a.cx, 3)?;
                (mem.base, mem.off)
            };
            let word = base | rs1.bits() << 15 | data << if store { 20 } else { 7 };
            if let Some(imm) = offset {
                if imm.modifier.is_none() {
                    a.constant(&imm, -2048, 2047, "a signed 12-bit immediate")?;
                }
                a.imm12(word, &imm, store)?
            } else {
                Insn::full(word)
            }
        }
        "b" | "sb" => {
            let rs1 = reg(a, 2)?;
            let rs2 = reg(a, 3)?;
            let target = ops.imm(a.cx, 4)?;
            if op == 0x63 {
                return a.branch(base, rs1, rs2, &target);
            }
            a.no_modifier(&target, "a branch target")?;
            Insn::full(base | rs1.bits() << 15 | rs2.bits() << 20).with_fix(
                target.expr,
                encode::kind_branch(),
                target.span,
            )
        }
        "u" => {
            let word = base | reg(a, 1)?.bits() << 7;
            let imm = ops.imm(a.cx, 2)?;
            if imm.modifier.is_none() {
                a.constant(&imm, 0, 0xfffff, "an unsigned 20-bit immediate")?;
            }
            a.imm20(word, &imm)?
        }
        "j" | "uj" => {
            let word = base | reg(a, 1)?.bits() << 7;
            let target = ops.imm(a.cx, 2)?;
            a.no_modifier(&target, "a jump target")?;
            Insn::full(word).with_fix(target.expr, encode::kind_jal(), target.span)
        }
        _ => return None,
    };
    a.emit_fixed(insn);
    Some(())
}

fn compact(a: &mut Asm<'_, '_>, r: Reg) -> Option<u32> {
    if !r.is_popular() {
        a.error(
            a.span,
            "this compressed field requires a register numbered 8 through 15",
        );
        return None;
    }
    Some(r.popular_bits())
}

fn compressed(a: &mut Asm<'_, '_>, format: &str, op: u32, ops: &Operands<'_>) -> Option<()> {
    let (limit, shift) = match format {
        "ca" => (63, 10),
        "cr" => (15, 12),
        _ => (7, 13),
    };
    let f = field(a, ops, 1, limit, "compressed function field")?;
    let base = op | f << shift;
    let reg = |a: &mut Asm<'_, '_>, i| register(a, ops, i, true);
    let small = |a: &mut Asm<'_, '_>, i| {
        let r = reg(a, i)?;
        compact(a, r)
    };
    let word = match format {
        "cr" => base | reg(a, 2)?.bits() << 7 | reg(a, 3)?.bits() << 2,
        "ca" => base | field(a, ops, 2, 3, "funct2")? << 5 | small(a, 3)? << 7 | small(a, 4)? << 2,
        "ci" => {
            let imm = ops.imm(a.cx, 3)?;
            let n = a.constant(&imm, -32, 31, "a signed CI immediate")? as u32;
            base | reg(a, 2)?.bits() << 7 | (n & 31) << 2 | (n & 32) << 7
        }
        "ciw" => base | small(a, 2)? << 2 | field(a, ops, 3, 255, "CIW immediate")? << 5,
        "css" => base | reg(a, 2)?.bits() << 2 | field(a, ops, 3, 63, "CSS immediate")? << 7,
        "cl" | "cs" => {
            let mem = ops.address(a.cx, 3, true)?;
            if !mem.base.is_x() {
                a.require(Ext::Zcf, ".insn")?;
            }
            let Some(imm) = mem.off else {
                a.error(mem.span, "a CL or CS field needs an explicit offset");
                return None;
            };
            let n = a.constant(&imm, 0, 31, "a compressed offset")? as u32;
            base | small(a, 2)? << 2 | compact(a, mem.base)? << 7 | (n & 3) << 5 | (n >> 2) << 10
        }
        "cb" => {
            let rs1 = small(a, 2)?;
            let target = ops.imm(a.cx, 3)?;
            if op == 1 && matches!(f, 6 | 7) {
                return a.branch(
                    0x63 | (f & 1) << 12,
                    Reg::x(rs1 as u8 + 8),
                    reg::ZERO,
                    &target,
                );
            }
            a.no_modifier(&target, "a branch target")?;
            a.emit_fixed(Insn::short((base | rs1 << 7) as u16).with_fix(
                target.expr,
                encode::kind_cb(),
                target.span,
            ));
            return Some(());
        }
        "cj" => {
            let target = ops.imm(a.cx, 2)?;
            if op == 1 && (f == 5 || f == 1 && !a.rv64()) {
                return a.jal(if f == 5 { reg::ZERO } else { reg::RA }, &target);
            }
            a.no_modifier(&target, "a jump target")?;
            a.emit_fixed(Insn::short(base as u16).with_fix(
                target.expr,
                encode::kind_cj(),
                target.span,
            ));
            return Some(());
        }
        _ => return None,
    };
    a.emit_fixed(Insn::short(word as u16));
    Some(())
}
