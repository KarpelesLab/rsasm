//! MVE modified immediates and transfers between core registers and Q lanes.

use super::{core, encode, instruction, q};
use crate::arch::AsmCtx;
use crate::arch::arm::operand::{Operand, OperandKind, VecKind};
use crate::arch::arm::{Insn, generic};
use crate::section::Variant;

/// The class numbers are those of the generated NEON immediate forms.
pub(super) fn class(name: &str) -> Option<u8> {
    Some(match name {
        "vmov" => 0,
        "vmvn" => 1,
        "vorr" => 2,
        "vbic" => 3,
        "vand" => 4,
        "vorn" => 5,
        _ => return None,
    })
}

pub(super) fn immediate(
    cx: &mut AsmCtx<'_>,
    class: u8,
    ty: &str,
    dest: &Operand,
    imm: &Operand,
) -> Option<u32> {
    let base = 0xef80_0050 | (q(cx, dest)? << 13);
    if class == 0 && matches!(ty, "f" | "f32") {
        // Loading an immediate bit pattern does not need floating-point arithmetic.
        if let OperandKind::Float(bits) = imm.kind
            && let Some(word) = generic::vector_float(bits, true)
        {
            return Some(base | word);
        }
        cx.error(imm.span, "expected an encodable floating-point literal");
        return None;
    }
    let size = match ty.strip_prefix(['i', 's', 'u']) {
        Some("8") if class < 2 => 8,
        Some("16") => 16,
        Some("32") => 32,
        Some("64") if class < 2 => 64,
        _ => {
            cx.error(imm.span, "invalid element type for a vector immediate");
            return None;
        }
    };
    let value = encode::imm_of(cx, imm)? as u64;
    match generic::vector_immediate(value, class, size, true) {
        Ok(word) => Some(base | word),
        Err(message) => {
            cx.error(imm.span, message);
            None
        }
    }
}

fn lane(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<(u32, u32)> {
    if let Some(v) = op.vec()
        && v.kind == VecKind::Q
        && v.n < 8
        && let Some(index) = v.lane
    {
        return Some((v.n.into(), index));
    }
    cx.error(op.span, "expected a lane of q0-q7");
    None
}

pub(in crate::arch::arm) fn lane_transfer(
    cx: &mut AsmCtx<'_>,
    ins: &Insn<'_>,
) -> Option<Vec<Variant>> {
    let suffix = ins.text.split_once('.').map_or("", |(_, t)| t);
    let ty = if suffix == "w" {
        ""
    } else {
        suffix.strip_prefix("w.").unwrap_or(suffix)
    };
    let word = match ins.ops {
        [a, b] => {
            let to_core = a.reg().is_some();
            let (r, v) = if to_core { (a, b) } else { (b, a) };
            let (qn, i) = lane(cx, v)?;
            let (size, code) = match ty {
                "8" | "i8" | "p8" if !to_core => (8, 1 << 22),
                "16" | "i16" | "p16" | "f16" if !to_core => (16, 1 << 5),
                "s8" | "u8" => (8, 1 << 22),
                "s16" | "u16" => (16, 1 << 5),
                "" | "32" | "i32" | "u32" | "s32" | "f32" => (32, 0),
                _ => {
                    cx.error(ins.span,"expected .s8, .u8, .s16, .u16 or .32 for extraction, or .8, .16 or .32 for insertion");
                    return None;
                }
            };
            if i >= 128 / size {
                cx.error(v.span, "lane index exceeds the vector width");
                return None;
            }
            // The byte offset splits over the D register number, opc1 and opc2.
            let byte = i * (size / 8);
            0xee00_0b10
                | code
                | (qn << 17)
                | (core(cx, r)? << 12)
                | (u32::from(to_core) << 20)
                | (u32::from(to_core && size != 32 && ty.starts_with('u')) << 23)
                | ((byte & 8) << 13)
                | ((byte & 4) << 19)
                | ((byte & 3) << 5)
        }
        [a, b, c, d] if ty.is_empty() => {
            let to_core = a.reg().is_some();
            let (r, s, v, w) = if to_core { (a, b, c, d) } else { (c, d, a, b) };
            let (qn, i) = lane(cx, v)?;
            let (qm, j) = lane(cx, w)?;
            if qn != qm || !matches!((i, j), (2, 0) | (3, 1)) {
                cx.error(
                    ins.span,
                    "expected lanes [2], [0] or [3], [1] of the same Q register",
                );
                return None;
            }
            let rt = core(cx, r)?;
            let rt2 = core(cx, s)?;
            if to_core && rt == rt2 {
                cx.error(ins.span, "the two destination registers must differ");
                return None;
            }
            0xec00_0f00 | (u32::from(!to_core) << 20) | (rt2 << 16) | (qn << 13) | (j << 4) | rt
        }
        _ => {
            cx.error(ins.span, "expected a VMOV transfer of one or two lanes");
            return None;
        }
    };
    Some(vec![instruction(word)])
}
