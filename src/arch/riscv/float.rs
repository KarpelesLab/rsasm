//! Scalar floating-point register forms and the Zfa literal field.
//!
//! The table handles extension selection and rounding modes. FP loads and
//! stores use the common address and relocation logic in asm.rs.

use super::asm::Asm;
use super::insn::Kind;
use super::isa;
use super::isa_data::Ext;
use super::operand::Operands;

/// Read a floating-point operand. Zfinx and its wider and narrower
/// variants use the integer register file, including RV32E's limit.
fn reg(a: &mut Asm<'_, '_>, ops: &Operands<'_>, i: usize, base: u32, inx: bool) -> Option<u32> {
    if !inx {
        return Some(ops.freg(a.cx, i)?.bits());
    }
    let r = ops.xreg(a.cx, i)?.bits();
    // fmt (bits 26:25) normally selects the FP precision. For a
    // conversion between FP formats, rs2 selects the source precision.
    let shift = if i == 1 && base & 0xf800_007f == 0x4000_0053 {
        20
    } else {
        25
    };
    if !a.rv64() && base >> shift & 3 == 1 && r & 1 != 0 {
        a.error(
            ops.piece_span(i),
            "a double-precision Zdinx operand needs an even register on RV32",
        );
        return None;
    }
    Some(r)
}

pub(super) fn encode(a: &mut Asm<'_, '_>, kind: Kind, base: u32, ops: &Operands<'_>) -> Option<()> {
    use Kind::*;
    let inx = isa::has(a.cx.state, Ext::Zfinx);
    let rd = if matches!(kind, FToX | FCmp | FCmpRev | FCvtMod) {
        ops.xreg(a.cx, 0)?.bits()
    } else {
        reg(a, ops, 0, base, inx)?
    };
    let rs1 = match kind {
        FImm => {
            let span = ops.piece_span(1);
            let Some(index) = literal(a.cx.sources.span_text(span)) else {
                a.error(
                    span,
                    "expected a Zfa floating-point literal, min, inf or nan",
                );
                return None;
            };
            index
        }
        XToF | XPairToF => ops.xreg(a.cx, 1)?.bits(),
        FCmpRev => reg(a, ops, 2, base, inx)?,
        _ => reg(a, ops, 1, base, inx)?,
    };
    let mut word = base | rd << 7 | rs1 << 15;
    match kind {
        F3 | F4 | FCmp => {
            word |= reg(a, ops, 2, base, inx)? << 20;
            if kind == F4 {
                word = super::encode::rs3(word, reg(a, ops, 3, base, inx)?);
            }
        }
        FCmpRev => word |= reg(a, ops, 1, base, inx)? << 20,
        FSign => word |= rs1 << 20,
        XPairToF => word |= ops.xreg(a.cx, 2)?.bits() << 20,
        FCvtMod if ops.word(a.cx, 2).as_deref() != Some("rtz") => {
            a.error(
                ops.piece_span(2),
                "fcvtmod.w.d requires the rtz rounding mode",
            );
            return None;
        }
        _ => {}
    }
    a.emit(word);
    Some(())
}

/// FLI uses the rs1 field as an index. Entry 1 has a different value for
/// each precision and is written as the symbolic constant `min`.
fn literal(text: &str) -> Option<u32> {
    const VALUES: [f64; 30] = [
        -1.0,
        f64::NAN,
        1.0 / 65536.0,
        1.0 / 32768.0,
        1.0 / 256.0,
        1.0 / 128.0,
        0.0625,
        0.125,
        0.25,
        0.3125,
        0.375,
        0.4375,
        0.5,
        0.625,
        0.75,
        0.875,
        1.0,
        1.25,
        1.5,
        1.75,
        2.0,
        2.5,
        3.0,
        4.0,
        8.0,
        16.0,
        128.0,
        256.0,
        32768.0,
        65536.0,
    ];
    let lower = text.to_ascii_lowercase();
    let text = lower.trim();
    match text {
        "min" => return Some(1),
        "inf" => return Some(30),
        "nan" => return Some(31),
        _ => {}
    }
    let (negative, value) = if let Some(v) = text.strip_prefix('-') {
        (true, v.trim_start())
    } else {
        (false, text.strip_prefix('+').unwrap_or(text).trim_start())
    };
    if value.starts_with(['+', '-']) {
        return None;
    }
    let value = if let Some(hex) = value.strip_prefix("0x") {
        hexadecimal(hex)?
    } else {
        value.parse::<f64>().ok()?
    };
    let value = if negative { -value } else { value };
    VALUES.iter().position(|&v| v == value).map(|i| i as u32)
}

/// Parse the significand as an integer and account for the radix point
/// in the binary exponent. Every encodable literal has at most three
/// significant bits, so a u32 suffices after removing trailing zeros.
fn hexadecimal(text: &str) -> Option<f64> {
    let (digits, exponent) = match text.split_once('p') {
        Some((digits, exp)) => (digits, exp.parse::<i64>().ok()?),
        None => (text, 0),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let digits = [whole, fraction].concat();
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let short = digits.trim_end_matches('0');
    let significand = u32::from_str_radix(short, 16).ok()?;
    let shift = (whole.len() as i64 - short.len() as i64).checked_mul(4)?;
    let exp = exponent.checked_add(shift)?;
    if !(-48..=16).contains(&exp) {
        return None;
    }
    Some(f64::from(significand) * 2.0f64.powi(exp as i32))
}
