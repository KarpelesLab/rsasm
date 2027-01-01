//! Optional GNU x86 instruction rewrites. Called only after the original
//! instruction has successfully encoded. Use normal selection and encoding
//! for each replacement so that a register, mode or CPU restriction can
//! rule it out without affecting the requested form.

use super::encode::{self, Prefixes, Target};
use super::operand::{Operand, OperandKind};
use super::option::{SIZE, SPEED};
use super::reg::{Reg, RegClass};
use super::{Enc, prefer_shorter_vex, resolve_mnemonic, select, truncate_diags};
use crate::arch::AsmCtx;
use crate::section::Variant;
use crate::source::Span;

pub(super) fn improve(
    cx: &mut AsmCtx<'_>,
    target: Target,
    name: &str,
    ops: &[Operand],
    original: &mut Variant,
) {
    let mark = cx.diags.len();
    let candidate = if matches!(name, "insertps" | "vinsertps" | "extractps")
        || name.starts_with("vextract")
        || name.starts_with("pextr")
        || name.starts_with("vpextr")
    {
        lanes(cx, target, name, ops)
    } else if name.starts_with(['v', 'p', 'k']) {
        vector(cx, target, name, ops)
    } else {
        integer(cx, target, name, ops)
    };
    if let Some(alt) = candidate
        && cx.diags.len() == mark
        && alt.bytes.len() <= original.bytes.len()
    {
        *original = alt;
    }
    truncate_diags(cx, mark);
}

fn alternative(
    cx: &mut AsmCtx<'_>,
    target: Target,
    name: &str,
    ops: &[Operand],
) -> Option<Variant> {
    // A register copy substituted for LEA retains its ModRM direction.
    let direction =
        (name == "mov" && ops.iter().all(|o| o.reg().is_some())).then_some(encode::Direction::Load);
    alternative_direction(cx, target, name, ops, direction)
}

fn alternative_direction(
    cx: &mut AsmCtx<'_>,
    target: Target,
    name: &str,
    ops: &[Operand],
    direction: Option<encode::Direction>,
) -> Option<Variant> {
    let resolved = resolve_mnemonic(name, cx.state.syntax)?;
    let prefixes = Prefixes::default();
    let mut matches = Vec::new();
    select(
        cx,
        target.bits,
        None,
        &resolved,
        ops,
        prefixes,
        &mut matches,
    );
    if matches.is_empty() {
        return None;
    }
    super::prefer_evex_when_required(&mut matches, ops, false);
    super::prefer_apx_when_required(&mut matches, ops);
    if let Some(direction) = direction {
        super::prefer_direction(&mut matches, ops, direction);
    }
    let def = *matches.first()?;
    let mut best = encode::encode(cx, target, def, ops, prefixes, None, Span::DUMMY)?;
    if def.enc == Enc::Vex {
        prefer_shorter_vex(cx, target, &matches, ops, prefixes, &mut best);
    }
    Some(best)
}

fn register(r: Reg, size: u8) -> Operand {
    Operand {
        kind: OperandKind::Reg(Reg {
            size,
            rex_required: size == 1 && r.class == RegClass::Gpr && (4..=7).contains(&r.num),
            ..r
        }),
        size_hint: None,
        decor: Default::default(),
        span: Span::DUMMY,
    }
}

fn integer(cx: &mut AsmCtx<'_>, target: Target, name: &str, ops: &[Operand]) -> Option<Variant> {
    let dst = ops.first()?.reg().filter(Reg::is_gpr)?;
    let size = dst.size;
    let speed = cx.state.features & SPEED != 0;
    let small = cx.state.features & SIZE != 0;
    let stem = match name {
        "movq" => "mov",
        "clr" | "clrb" | "clrw" | "clrl" | "clrd" | "clrq" => "xor",
        "shlb" | "shlw" | "shll" | "shlq" | "sal" | "salb" | "salw" | "sall" | "sald" | "salq" => {
            "shl"
        }
        "testb" | "testw" | "testl" | "testd" | "testq" => "test",
        "andb" | "andw" | "andl" | "andd" | "andq" => "and",
        "orb" | "orw" | "orl" | "ord" | "orq" => "or",
        "xorb" | "xorw" | "xorl" | "xord" | "xorq" => "xor",
        "subb" | "subw" | "subl" | "subd" | "subq" => "sub",
        "addb" | "addw" | "addl" | "addd" | "addq" => "add",
        "leaw" | "leal" | "lead" | "leaq" => "lea",
        "btw" | "btl" | "btd" | "btq" => "bt",
        "btcw" | "btcl" => "btc",
        "btrw" | "btrl" => "btr",
        "btsw" | "btsl" => "bts",
        _ => name,
    };
    let imm = |o: &Operand| match o.kind {
        OperandKind::Imm(e) => cx.constant(e),
        _ => None,
    };

    // SHL by one doubles its register. A variable count, a memory operand
    // or a request to optimize for size keeps the shift.
    if small
        && stem == "shl"
        && size >= 4
        && let [d, a, n] = ops
        && a.reg() == Some(dst)
    {
        return alternative(cx, target, "shl", &[d.clone(), n.clone()]);
    }
    if !small && stem == "shl" {
        let src = match ops {
            [d] => d,
            [d, n] if imm(n) == Some(1) => d,
            [_, s, n] if imm(n) == Some(1) => s,
            _ => return None,
        };
        let r = src.reg()?;
        if r == dst && (ops.len() != 3 || size >= 4) {
            return alternative(cx, target, "add", &[src.clone(), src.clone()]);
        }
        return alternative(
            cx,
            target,
            "add",
            &[ops[0].clone(), src.clone(), src.clone()],
        );
    }

    let clears = matches!(stem, "xor" | "sub");
    let logical = matches!(stem, "and" | "or");
    if let [d, a, b] = ops {
        // APX NDD byte and word results zero the rest of the register,
        // unlike a destructive byte or word instruction. Equal XOR/SUB
        // inputs still make an all-zero result at any width.
        if clears && a.reg().is_some() && a.reg() == b.reg() {
            let r = register(dst, 4);
            return alternative(cx, target, stem, &[r.clone(), r]);
        }
        if size >= 4 && (clears || logical || stem == "add") {
            let other = if a.reg() == Some(dst) {
                b
            } else if stem != "sub" && (speed || small) && b.reg() == Some(dst) {
                a
            } else {
                return None;
            };
            return alternative(cx, target, stem, &[d.clone(), other.clone()]);
        }
        return None;
    }
    let [_, s] = ops else { return None };

    if let Some(src) = s.reg() {
        if src == dst {
            if clears && size == 8 {
                let r = register(dst, 4);
                return alternative(cx, target, stem, &[r.clone(), r]);
            }
            // A 32-bit write in long mode clears the upper half. TEST
            // would leave it intact and cannot replace AND/OR there.
            if speed && logical && !(size == 4 && target.bits == 64) {
                return alternative(cx, target, "test", ops);
            }
        }
        // MOVZBW from a low byte to its own word just clears the high
        // byte. Only AX through BX have an addressable high byte.
        if small
            && name.starts_with("movz")
            && src.class == RegClass::Gpr
            && src.size == 1
            && size == 2
            && dst.num == src.num
            && dst.num < 4
        {
            let high = Reg {
                class: RegClass::GprHigh,
                num: 4 + src.num,
                ..src
            };
            let zero = Operand {
                kind: OperandKind::Imm(cx.exprs.int(0, s.span)),
                ..s.clone()
            };
            return alternative(cx, target, "mov", &[register(high, 1), zero]);
        }
        if name.starts_with("movs") && src.is_gpr() && src.num == 0 && dst.num == 0 {
            let extend = match (src.size, size) {
                (1, 2) => "cbw",
                (2, 4) => "cwde",
                (4, 8) => "cdqe",
                _ => return None,
            };
            return alternative(cx, target, extend, &[]);
        }
        return None;
    }

    if stem == "lea"
        && let OperandKind::Mem(m) = &s.kind
    {
        if m.rip_relative || m.seg.is_some() || m.scale != 1 {
            return None;
        }
        let disp = match m.disp {
            Some(e) => cx.constant(e)?,
            None => 0,
        };
        match (m.base, m.index) {
            (Some(src), None) | (None, Some(src)) if disp == 0 && src.is_gpr() => {
                // With a 32-bit address the result is zero-extended into
                // the 64-bit destination, exactly what MOV r32 does.
                if src.size < 4 && size > src.size {
                    return None;
                }
                let w = size.min(src.size);
                return alternative(cx, target, "mov", &[register(dst, w), register(src, w)]);
            }
            (None, None)
                if m.addr_size >= size
                    && i32::try_from(disp).is_ok()
                    && (size >= 4 || (-32768..=65535).contains(&disp)) =>
            {
                let w = if size == 8 && disp >= 0 { 4 } else { size };
                let value = Operand {
                    kind: OperandKind::Imm(m.disp?),
                    size_hint: None,
                    ..s.clone()
                };
                return alternative(cx, target, "mov", &[register(dst, w), value]);
            }
            _ => return None,
        }
    }

    let n = imm(s)?;
    // AND and TEST need the sign flag. The sign bit of the narrower
    // result must be known clear. MOV does not affect flags.
    let width = match stem {
        "mov" if size == 8 && u32::try_from(n).is_ok() => 4,
        s if (s == "test" || s.starts_with("ctest"))
            && small
            && size > 1
            && (0..=127).contains(&n)
            && (target.bits == 64 || dst.num <= 3) =>
        {
            1
        }
        "test" | "and" if size == 8 && dst.num < 8 && (0..=0x7fff_ffff).contains(&n) => 4,
        "bt" if size == 8 && dst.num & 8 == 0 && (0..32).contains(&n) => 4,
        "bt" | "btc" | "btr" | "bts" if size == 4 && target.bits == 16 && (0..16).contains(&n) => 2,
        // Bit modification must preserve the high 32 bits in long mode.
        "bt" | "btc" | "btr" | "bts"
            if size == 2
                && target.bits != 16
                && (stem == "bt" || target.bits == 32)
                && (0..16).contains(&n) =>
        {
            4
        }
        _ => return None,
    };
    alternative(cx, target, stem, &[register(dst, width), s.clone()])
}

fn vector(cx: &mut AsmCtx<'_>, target: Target, name: &str, ops: &[Operand]) -> Option<Variant> {
    let advanced = cx.state.features & (SPEED | SIZE) != 0;
    let small = cx.state.features & SIZE != 0;
    let equal = matches!(ops, [.., a, b] if a.reg().is_some() && a.reg() == b.reg());
    // Shift a packed integer register one bit by adding it to itself.
    // Memory sources need a real shift to avoid changing the access.
    if let [d, .., n] = ops
        && let OperandKind::Imm(e) = n.kind
        && matches!(
            name,
            "psllw" | "pslld" | "psllq" | "vpsllw" | "vpslld" | "vpsllq"
        )
        && cx.constant(e) == Some(1)
    {
        let add = match name {
            "psllw" => "paddw",
            "pslld" => "paddd",
            // MMX has PSLLQ. Its PADDQ requires SSE2.
            "psllq" if d.reg()?.class != RegClass::Mmx => "paddq",
            "vpsllw" => "vpaddw",
            "vpslld" => "vpaddd",
            "vpsllq" => "vpaddq",
            _ => return None,
        };
        return match ops {
            [_, _] => alternative(cx, target, add, &[d.clone(), d.clone()]),
            [_, a, _] if a.reg().is_some() => {
                alternative(cx, target, add, &[d.clone(), a.clone(), a.clone()])
            }
            _ => None,
        };
    }
    if equal && ops.iter().all(|o| o.decor.is_empty()) {
        let replacement = match name {
            "pcmpgtb" | "pcmpgtw" | "pcmpgtd" | "pcmpgtq" => Some("pxor"),
            "vpcmpgtb" | "vpcmpgtw" | "vpcmpgtd" | "vpcmpgtq" => Some("vpxor"),
            "pcmpeqq" if small => Some("pcmpeqd"),
            // An EVEX comparison writes one mask bit per lane. Changing
            // the lane width would double the number of significant bits.
            "vpcmpeqq" if small && ops[0].reg()?.is_vector() && ops.last()?.reg()?.num < 8 => {
                Some("vpcmpeqd")
            }
            "kxord" | "kxorq" => Some("kxorw"),
            "kandnd" | "kandnq" => Some("kandnw"),
            _ => None,
        };
        if let Some(replacement) = replacement {
            if replacement == "vpxor"
                && let [dst, src, _] = ops
                && let Some(r) = src.reg()
                && r.num >= 8
            {
                // Both sources cancel. Use register zero so no B bit
                // is needed and the prefix can use its two-byte form.
                let zero = register(Reg { num: 0, ..r }, r.size);
                return alternative(cx, target, replacement, &[dst.clone(), zero.clone(), zero]);
            }
            return alternative(cx, target, replacement, ops);
        }
    }
    if small
        && name == "vpbroadcastq"
        && let [d, s] = ops
        && d.reg()?.class == RegClass::Xmm
        && d.decor.is_empty()
        && s.reg()?.class == RegClass::Xmm
        && s.reg()?.num < 8
    {
        return alternative(
            cx,
            target,
            "vpunpcklqdq",
            &[d.clone(), s.clone(), s.clone()],
        );
    }

    // An unmasked VEX write clears the part above the vector length.
    // Repeated sources in XOR or ANDN clear every element, so 128 bits
    // suffice even for a full ZMM result. A merging mask preserves data.
    let vex = match name {
        "vmovdqa32" | "vmovdqa64" => "vmovdqa",
        "vmovdqu8" | "vmovdqu16" | "vmovdqu32" | "vmovdqu64" => "vmovdqu",
        "vpandd" | "vpandq" => "vpand",
        "vpandnd" | "vpandnq" => "vpandn",
        "vpord" | "vporq" => "vpor",
        "vpxord" | "vpxorq" => "vpxor",
        "vxorps" | "vxorpd" | "vpxor" | "vandnps" | "vandnpd" | "vpandn" | "vpsubb" | "vpsubw"
        | "vpsubd" | "vpsubq" | "vpand" | "vpor" => name,
        _ => return None,
    };
    let high = ops.iter().any(|o| o.reg().is_some_and(|r| r.num >= 16));
    if ops
        .iter()
        .any(|o| o.decor.broadcast.is_some() || o.decor.mask.is_some() && !o.decor.zeroing)
    {
        return None;
    }
    if let [_, a, b] = ops
        && equal
        // High registers always need EVEX. A ZMM source does not imply
        // AVX512VL support, but a YMM or XMM EVEX source already does.
        && (!high || advanced && a.reg()?.size <= 32)
        && matches!(
            vex,
            "vpxor" | "vxorps" | "vxorpd" | "vpandn" | "vandnps" | "vandnpd"
            | "vpsubb" | "vpsubw" | "vpsubd" | "vpsubq"
        )
    {
        let xmm = |o: &Operand| {
            Some(register(
                Reg {
                    class: RegClass::Xmm,
                    ..o.reg()?
                },
                16,
            ))
        };
        let form = if high { name } else { vex };
        return alternative(cx, target, form, &[xmm(&ops[0])?, xmm(a)?, xmm(b)?]);
    }
    if high || ops.iter().any(|o| !o.decor.is_empty()) {
        return None;
    }
    if advanced
        && matches!(vex, "vpand" | "vpor" | "vpxor")
        && let [dst, a, b] = ops
        && a.reg().is_some_and(|r| r.num < 8)
        && b.reg().is_some_and(|r| r.num >= 8)
    {
        return alternative(cx, target, vex, &[dst.clone(), b.clone(), a.clone()]);
    }
    if name == vex {
        return None;
    }
    alternative(cx, target, vex, ops)
}

/// Lane zero can be read with a scalar or short vector move. INSERTPS
/// also describes a scalar merge, a scalar load, or an all-zero result.
/// Keep every memory access and preserve the instruction's mask semantics.
fn lanes(cx: &mut AsmCtx<'_>, target: Target, name: &str, ops: &[Operand]) -> Option<Variant> {
    let [dst, rest @ .., src, imm] = ops else {
        return None;
    };
    let OperandKind::Imm(e) = imm.kind else {
        return None;
    };
    let control = u8::try_from(cx.constant(e)?).ok()?;
    if ops.iter().any(|o| !o.decor.is_empty()) {
        return None;
    }
    let avx = name.starts_with('v');
    if matches!(name, "insertps" | "vinsertps") {
        let mov = if avx { "vmovss" } else { "movss" };
        if src.is_mem() {
            // The top two bits select a register lane and are ignored
            // by the memory form. All lanes above the first must clear.
            if control & 0x3f == 0x0e {
                return alternative(cx, target, mov, &[dst.clone(), src.clone()]);
            }
        } else if control == 0 {
            return alternative(cx, target, mov, &ops[..ops.len() - 1]);
        } else if control & 15 == 15 {
            return if avx {
                alternative(
                    cx,
                    target,
                    "vxorps",
                    &[dst.clone(), dst.clone(), dst.clone()],
                )
            } else {
                alternative(cx, target, "xorps", &[dst.clone(), dst.clone()])
            };
        }
        return None;
    }

    if !rest.is_empty() || control != 0 {
        return None;
    }
    let scalar = match name {
        "extractps" if dst.is_mem() => Some("movss"),
        "vextractps" if dst.is_mem() => Some("vmovss"),
        "extractps" | "pextrd" => Some("movd"),
        "vextractps" | "vpextrd" => Some("vmovd"),
        "pextrq" => Some("movq"),
        "vpextrq" => Some("vmovq"),
        _ => None,
    };
    if let Some(mov) = scalar {
        return alternative(cx, target, mov, &[dst.clone(), src.clone()]);
    }

    // An extraction store makes no alignment promise. Use an unaligned
    // move even if the address itself appears to be aligned.
    let source = src.reg()?;
    let wide = source.num >= 16
        || dst.reg().is_some_and(|r| r.num >= 16)
        || matches!(&dst.kind, OperandKind::Mem(m) if m.base.is_some_and(|r| r.num >= 16) || m.index.is_some_and(|r| r.num >= 16));
    let (width, aligned, unaligned) = match name {
        "vextractf128" | "vextractf32x4" => (16, "vmovaps", "vmovups"),
        "vextractf32x8" => (32, "vmovaps", "vmovups"),
        "vextractf64x2" => (16, "vmovapd", "vmovupd"),
        "vextractf64x4" => (32, "vmovapd", "vmovupd"),
        "vextracti32x4" if wide => (16, "vmovdqa32", "vmovdqu32"),
        "vextracti32x8" if wide => (32, "vmovdqa32", "vmovdqu32"),
        "vextracti64x2" if wide => (16, "vmovdqa64", "vmovdqu64"),
        "vextracti64x4" if wide => (32, "vmovdqa64", "vmovdqu64"),
        "vextracti128" | "vextracti32x4" | "vextracti64x2" => (16, "vmovdqa", "vmovdqu"),
        "vextracti32x8" | "vextracti64x4" => (32, "vmovdqa", "vmovdqu"),
        _ => return None,
    };
    let mov = if dst.is_mem() || cx.state.features & super::option::UNALIGNED_MOVES != 0 {
        unaligned
    } else {
        aligned
    };
    let class = if width == 16 {
        RegClass::Xmm
    } else {
        RegClass::Ymm
    };
    let src = register(Reg { class, ..source }, width);
    alternative_direction(
        cx,
        target,
        mov,
        &[dst.clone(), src],
        Some(encode::Direction::Store),
    )
}
