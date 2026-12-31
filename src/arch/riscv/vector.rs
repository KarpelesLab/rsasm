//! RISC-V V 1.0, embedded vector subsets and additional Zv instructions.
//!
//! The static table records each spelling separately, including aliases
//! that reverse or duplicate source registers. Element widths and register
//! groups usually depend on the run-time value of vtype. Check only
//! constraints that can be proved from the instruction itself.

mod table;

use super::asm::Asm;
use super::encode::Insn;
use super::isa;
use super::isa_data::Ext;
use super::operand::Operands;

#[derive(Clone, Copy)]
enum Field {
    Vd,
    Vs1,
    Vs2,
    Both, // same register in vs1 and vs2
    All,  // same register in vd, vs1 and vs2
    Carry,
    Rd,
    Rs1,
    Rs2,
    Fd,
    Fs1,
    Base,
    Simm5,
    Uimm5,
    Uimm6,
    Compare, // encode the threshold minus one
    Vtype10,
    Vtype11,
    Group8, // dot-product register group and index share vs2
    Index8,
}

const MASK: u8 = 1;
const NO_V0: u8 = 2;
const NO_VS1: u8 = 4;
const NO_VS2: u8 = 8;
const WHOLE: u8 = 16;
const INDEX64: u8 = 32;
const UNMASKED: u32 = 1 << 25;

struct Def {
    name: &'static str,
    base: u32,
    extensions: &'static [Ext],
    fields: &'static [Field],
    flags: u8,
}

const fn row(
    name: &'static str,
    base: u32,
    extensions: &'static [Ext],
    fields: &'static [Field],
    flags: u8,
) -> Def {
    Def {
        name,
        base,
        extensions,
        fields,
        flags,
    }
}

fn lookup(name: &str) -> Option<&'static Def> {
    let i = table::TABLE.binary_search_by(|d| d.name.cmp(name)).ok()?;
    Some(&table::TABLE[i])
}

/// Fixed opcodes used internally for the comparison pseudoinstructions.
fn op(name: &'static str) -> u32 {
    lookup(name).expect("core vector opcode").base
}

fn vreg(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize) -> Option<u32> {
    if let Some(name) = ops.word(a.cx, i)
        && let Some(digits) = name.strip_prefix('v')
        && (digits.len() == 1 || digits.len() == 2 && !digits.starts_with('0'))
        && let Ok(n @ 0..=31) = digits.parse::<u32>()
    {
        return Some(n);
    }
    a.error(
        ops.piece_span(i),
        "expected a vector register v0 through v31",
    );
    None
}

fn mask(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize) -> Option<()> {
    if ops.word(a.cx, i).as_deref() != Some("v0.t") {
        a.error(ops.piece_span(i), "expected the vector mask v0.t");
        return None;
    }
    Some(())
}

fn immediate(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize, lo: i64, hi: i64) -> Option<i64> {
    let imm = ops.imm(a.cx, i)?;
    a.constant(&imm, lo, hi, "vector immediate")
}

/// Symbolic vtype fields appear in order, with omitted fields defaulting
/// to e8, m1, tu, mu in GNU syntax. A numeric encoding stands alone.
fn vtype(a: &mut Asm<'_, '_>, ops: &Operands<'_>, limit: i64) -> Option<u32> {
    let mut last = 0;
    let mut value = 0;
    for i in 2..ops.len() {
        let (position, bits) = match ops.word(a.cx, i).as_deref() {
            Some("e8") => (1, 0),
            Some("e16") => (1, 1 << 3),
            Some("e32") => (1, 2 << 3),
            Some("e64") => (1, 3 << 3),
            Some(alt @ ("e8alt" | "e16alt")) => {
                use Ext::*;
                let support = [
                    Zvfqwbdota8f,
                    Zvfqwdota8f,
                    Zvfwbdota16bf,
                    Zvfwdota16bf,
                    Zvqwbdota8i,
                    Zvqwbdota16i,
                    Zvqwdota8i,
                    Zvqwdota16i,
                ];
                if !support.iter().any(|&e| isa::has(a.cx.state, e)) {
                    a.error(
                        ops.piece_span(i),
                        "alternate vtype needs a supporting dot-product extension",
                    );
                    return None;
                }
                (1, 1 << 8 | u32::from(alt == "e16alt") << 3)
            }
            Some("m1") => (2, 0),
            Some("m2") => (2, 1),
            Some("m4") => (2, 2),
            Some("m8") => (2, 3),
            Some("mf8") => (2, 5),
            Some("mf4") => (2, 6),
            Some("mf2") => (2, 7),
            Some("tu") => (3, 0),
            Some("ta") => (3, 1 << 6),
            Some("mu") => (4, 0),
            Some("ma") => (4, 1 << 7),
            _ if ops.len() == 3 => return Some(immediate(a, ops, i, 0, limit)? as u32),
            _ => {
                a.error(ops.piece_span(i), "invalid vector type field");
                return None;
            }
        };
        if position <= last {
            a.error(
                ops.piece_span(i),
                "expected vtype in SEW, LMUL, tail, mask order",
            );
            return None;
        }
        last = position;
        value |= bits;
    }
    Some(value)
}

fn check_registers(a: &mut Asm<'_, '_>, def: &Def, word: u32) -> Option<()> {
    let vd = word >> 7 & 31;
    let vs1 = word >> 15 & 31;
    let vs2 = word >> 20 & 31;
    if def.flags & NO_V0 != 0 && word & UNMASKED == 0 && vd == 0 {
        a.error(
            a.span,
            "vector destination cannot overlap the mask or carry register v0",
        );
        return None;
    }
    if def.flags & NO_VS1 != 0 && vd == vs1 || def.flags & NO_VS2 != 0 && vd == vs2 {
        a.error(a.span, "vector destination cannot overlap the source");
        return None;
    }
    let memory = matches!(word & 127, 0x07 | 0x27);
    if def.flags & WHOLE != 0 {
        // nf encodes the count for whole-register transfers. vmv<nr>r.v
        // uses the low three bits of the immediate for the same purpose.
        let n = if memory { word >> 29 } else { vs1 & 7 } + 1;
        if !vd.is_multiple_of(n) || !memory && !vs2.is_multiple_of(n) {
            a.error(
                a.span,
                format!("whole-register operands must be aligned to {n} registers"),
            );
            return None;
        }
    }
    if memory {
        let end = vd + (word >> 29) + 1;
        if end > 32 {
            a.error(a.span, "vector register group extends past v31");
            return None;
        }
        if word & 127 == 0x07
            && word >> 29 != 0
            && word & (1 << 26) != 0
            && (vd..end).contains(&vs2)
        {
            a.error(
                a.span,
                "destination of an indexed segment load cannot overlap the index",
            );
            return None;
        }
    }
    Some(())
}

pub(super) fn encode(a: &mut Asm<'_, '_>, name: &str, ops: &Operands<'_>) -> Option<()> {
    use Field::*;
    if matches!(name, "vmsge.vx" | "vmsgeu.vx") {
        return compare_ge(a, name, ops);
    }
    let Some(def) = lookup(name) else {
        a.error(a.span, format!("unknown instruction `{name}`"));
        return None;
    };
    if !def.extensions.iter().any(|&e| isa::has(a.cx.state, e)) {
        let needed = def
            .extensions
            .iter()
            .map(|&e| isa::name(e))
            .collect::<Vec<_>>()
            .join(" or ");
        a.error(
            a.span,
            format!("`{name}` requires RISC-V extension {needed}"),
        );
        return None;
    }
    if def.flags & INDEX64 != 0 && !a.rv64() {
        a.error(a.span, "64-bit vector indices require RV64");
        return None;
    }
    let mut word = def.base;
    let count = def.fields.len();
    if def.flags & MASK != 0 {
        ops.arity(a.cx, name, &[count, count + 1])?;
        if ops.len() == count {
            word |= UNMASKED;
        } else {
            mask(a, ops, count)?;
        }
    } else if matches!(def.fields.last(), Some(Vtype10 | Vtype11)) {
        ops.arity(a.cx, name, &[3, 4, 5, 6])?;
    } else {
        ops.arity(a.cx, name, &[count])?;
    }
    for (i, &field) in def.fields.iter().enumerate() {
        let bits = match field {
            Vd => vreg(a, ops, i)? << 7,
            Vs1 => vreg(a, ops, i)? << 15,
            Vs2 => vreg(a, ops, i)? << 20,
            Both | All => {
                let v = vreg(a, ops, i)?;
                v << 15 | v << 20 | if matches!(field, All) { v << 7 } else { 0 }
            }
            Carry => {
                if vreg(a, ops, i)? != 0 {
                    a.error(
                        ops.piece_span(i),
                        "expected vector carry or selector register v0",
                    );
                    return None;
                }
                0
            }
            Rd => ops.xreg(a.cx, i)?.bits() << 7,
            Rs1 => ops.xreg(a.cx, i)?.bits() << 15,
            Rs2 => ops.xreg(a.cx, i)?.bits() << 20,
            Fd => ops.freg(a.cx, i)?.bits() << 7,
            Fs1 => ops.freg(a.cx, i)?.bits() << 15,
            Base => {
                let mem = ops.mem(a.cx, i)?;
                if let Some(off) = mem.off {
                    a.constant(&off, 0, 0, "vector memory offset")?;
                }
                mem.base.bits() << 15
            }
            Simm5 => (immediate(a, ops, i, -16, 15)? as u32 & 31) << 15,
            Uimm5 => (immediate(a, ops, i, 0, 31)? as u32) << 15,
            Uimm6 => {
                let n = immediate(a, ops, i, 0, 63)? as u32;
                (n & 31) << 15 | (n >> 5) << 26
            }
            Compare => {
                let n = immediate(a, ops, i, -15, 16)?;
                if n == 0 && matches!(name, "vmsgeu.vi" | "vmsltu.vi") {
                    // An unsigned threshold of zero has no predecessor.
                    // Compare vs2 with itself to yield true or false.
                    let vs2 = word >> 20 & 31;
                    let base = op(if name == "vmsgeu.vi" {
                        "vmseq.vv"
                    } else {
                        "vmsne.vv"
                    });
                    word = base | (word & (UNMASKED | 31 << 7 | 31 << 20));
                    vs2 << 15
                } else {
                    ((n - 1) as u32 & 31) << 15
                }
            }
            Vtype10 => vtype(a, ops, 1023)? << 20,
            Vtype11 => vtype(a, ops, 2047)? << 20,
            Group8 => {
                let v = vreg(a, ops, i)?;
                if v % 8 != 0 {
                    a.error(
                        ops.piece_span(i),
                        "expected a register group aligned to 8 registers",
                    );
                    return None;
                }
                v << 20
            }
            Index8 => {
                let n = immediate(a, ops, i, 0, 56)? as u32;
                if n % 8 != 0 {
                    a.error(
                        ops.piece_span(i),
                        "dot-product index must be a multiple of 8",
                    );
                    return None;
                }
                (n / 8) << 20
            }
        };
        word |= bits;
    }
    check_registers(a, def, word)?;
    a.emit_fixed(Insn::full(word));
    Some(())
}

/// Expand vmsge[u].vx using vmslt[u].vx. For a masked operation only
/// active bits may change. A temporary is needed if vd is the mask.
fn compare_ge(a: &mut Asm<'_, '_>, name: &str, ops: &Operands<'_>) -> Option<()> {
    a.require(Ext::Zve32x, name)?;
    ops.arity(a.cx, name, &[3, 4, 5])?;
    let d = vreg(a, ops, 0)?;
    let s = vreg(a, ops, 1)?;
    let x = ops.xreg(a.cx, 2)?.bits();
    let lt = op(if name == "vmsge.vx" {
        "vmslt.vx"
    } else {
        "vmsltu.vx"
    });
    fn emit(a: &mut Asm<'_, '_>, base: u32, vd: u32, vs2: u32, vs1: u32) {
        a.emit_fixed(Insn::full(base | vd << 7 | vs2 << 20 | vs1 << 15));
    }
    if ops.len() == 3 {
        emit(a, lt | UNMASKED, d, s, x);
        emit(a, op("vmnand.mm"), d, d, d);
        return Some(());
    }
    mask(a, ops, 3)?;
    if ops.len() == 4 {
        if d == 0 {
            a.error(
                a.span,
                "masked vmsge with destination v0 needs a temporary register",
            );
            return None;
        }
        emit(a, lt, d, s, x);
        emit(a, op("vmxor.mm"), d, d, 0);
    } else {
        let temp = vreg(a, ops, 4)?;
        if temp == 0 || temp == d {
            a.error(
                ops.piece_span(4),
                "temporary must differ from v0 and the destination",
            );
            return None;
        }
        emit(a, lt | UNMASKED, temp, s, x);
        if d == 0 {
            emit(a, op("vmandn.mm"), d, 0, temp);
        } else {
            emit(a, op("vmandn.mm"), temp, 0, temp);
            emit(a, op("vmandn.mm"), d, d, 0);
            emit(a, op("vmor.mm"), d, temp, d);
        }
    }
    Some(())
}
