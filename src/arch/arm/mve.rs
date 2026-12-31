//! The ARMv8.1-M M-Profile Vector Extension (MVE).
//!
//! Vector instructions use q0-q7. Many names also have VFP or NEON
//! meanings, so this encoder owns instructions with a Q operand only
//! on MVE targets, plus the instructions that operate on predicates.
//! Keeping the VPT state with the current section prevents instructions
//! in another section from consuming a predicate.

mod memory;
mod moves;
mod table;

pub(super) use moves::lane_transfer;

use super::mprofile::{even, instruction, odd, register as core};
use super::operand::{Operand, Parser, VecKind};
use super::{cpu, cpu_data, encode, insn, thumb};
use crate::arch::{AsmCtx, InsnRequest};
use crate::lexer::TokKind;
use crate::section::Variant;
use crate::source::Span;
use std::borrow::Cow;

const SHIFT: u32 = 28;
pub(super) const SECTION_STATE: u64 = 0x1f << SHIFT;

/// Predicate instructions may name no vectors at all. For the overloaded
/// mnemonics keep the existing VFP path for instructions on S and D registers.
pub(super) fn is_vector(cx: &AsmCtx<'_>, req: &InsnRequest<'_>, text: &str) -> bool {
    text.starts_with("vpt")
        || text.starts_with("vpst")
        || text.starts_with("vctp")
        || text.starts_with("vpnot")
        || req.operands.iter().any(|tok| {
            let TokKind::Ident(n) = tok.kind else {
                return false;
            };
            let reg = cx.arm_register(n);
            let name = reg.as_bytes();
            matches!(name.first(), Some(b'q' | b'Q'))
                && name.len() > 1
                && name[1..].iter().all(u8::is_ascii_digit)
        })
}

/// The low four bits hold the encoded mask. Bit 4 remembers whether the
/// current slot is Else. Each set mask bit flips the polarity for the
/// following slot, except the final set bit which ends the block.
pub(super) fn advance_predicate(cx: &mut AsmCtx<'_>) -> Option<char> {
    let mask = (cx.state.private & SECTION_STATE) >> SHIFT;
    if mask == 0 {
        return None;
    }
    let next = if mask & 7 == 0 {
        0
    } else {
        ((mask << 1) & 31) ^ (mask & 16)
    };
    cx.state.private = (cx.state.private & !SECTION_STATE) | (next << SHIFT);
    Some(if mask & 16 == 0 { 't' } else { 'e' })
}

pub(super) fn consume_predicate(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    text: &mut String,
) -> Option<bool> {
    let Some(suffix) = advance_predicate(cx) else {
        return Some(false);
    };
    let stem = text.split('.').next()?;
    if !stem.ends_with(suffix)
        || !stem.starts_with('v')
        || stem.starts_with("vpst")
        || stem.starts_with("vpt")
        || !cpu::has(cx.state, cpu_data::MVE)
        || !is_vector(cx, req, text)
    {
        cx.error(
            req.mnemonic_span,
            format!("this VPT block needs a vector instruction with a `{suffix}` suffix"),
        );
        return None;
    }
    text.remove(stem.len() - 1);
    Some(true)
}

fn start_predicate(cx: &mut AsmCtx<'_>, span: Span, letters: &str) -> Option<u32> {
    if letters.len() > 3 || !letters.bytes().all(|c| c == b't' || c == b'e') {
        cx.error(span, "VPT and VPST take up to three more t or e letters");
        return None;
    }
    let mut mask = 8 >> letters.len();
    let mut previous = b't';
    for (i, c) in letters.bytes().enumerate() {
        if c != previous {
            mask |= 8 >> i;
        }
        previous = c;
    }
    cx.state.private = (cx.state.private & !SECTION_STATE) | (u64::from(mask) << SHIFT);
    Some(((mask & 8) << 19) | ((mask & 7) << 13))
}

fn q(cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
    let Some(v) = op
        .vec()
        .filter(|v| v.kind == VecKind::Q && v.n < 8 && !v.all && v.lane.is_none())
    else {
        cx.error(op.span, "expected a whole MVE register q0-q7");
        return None;
    };
    Some(u32::from(v.n))
}

fn check_fp(cx: &mut AsmCtx<'_>, span: Span) -> Option<()> {
    if !cpu::has(cx.state, cpu_data::MVE_FP) {
        cx.error(
            span,
            "floating-point MVE instructions need the mve.fp extension",
        );
        return None;
    }
    Some(())
}

fn compare(cx: &mut AsmCtx<'_>, span: Span, ty: &str, ops: &[Operand]) -> Option<u32> {
    let [cc, qn, other] = ops else {
        cx.error(
            span,
            "expected a comparison condition, Q register and vector, core register or zr",
        );
        return None;
    };
    let Some((kind, size)) = ty.split_at_checked(1) else {
        cx.error(span, "expected an MVE comparison element type");
        return None;
    };
    let base = match (kind, size) {
        ("i" | "u" | "s", "8") => 0xfe01_0f00,
        ("i" | "u" | "s", "16") => 0xfe11_0f00,
        ("i" | "u" | "s", "32") => 0xfe21_0f00,
        ("f", "16" | "32") => {
            check_fp(cx, span)?;
            if size == "16" {
                0xfe31_0f00
            } else {
                0xee31_0f00
            }
        }
        _ => {
            cx.error(span, format!("unsupported MVE comparison type `.{ty}`"));
            return None;
        }
    };
    let code = match (kind, cc.word.as_deref().and_then(insn::condition)) {
        ("i" | "f", Some(n @ 0..=1)) => u32::from(n),
        ("u", Some(2)) => 2,
        ("u", Some(8)) => 3,
        ("s" | "f", Some(n @ 10..=13)) => u32::from(n) - 6,
        _ => {
            cx.error(cc.span, format!("invalid comparison condition for `.{ty}`"));
            return None;
        }
    };
    let word = base | (q(cx, qn)? << 17) | ((code & 4) << 10) | ((code & 1) << 7);
    if other.vec().is_some() {
        Some(word | (q(cx, other)? << 1) | ((code & 2) >> 1))
    } else {
        let rm = if other.word.as_deref() == Some("zr") {
            15
        } else {
            core(cx, other)?
        };
        Some(word | (1 << 6) | ((code & 2) << 4) | rm)
    }
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    text: &str,
    predicated: bool,
) -> Option<Vec<Variant>> {
    let span = req.mnemonic_span;
    if thumb::itstate(cx) != 0 {
        cx.error(
            span,
            "vector instructions use VPT predication outside an IT block",
        );
        return None;
    }
    thumb::close_implicit_it(cx.state);
    let (name, suffix) = text.split_once('.').unwrap_or((text, ""));
    // Width precedes the type, even for instructions with no narrow form.
    let key = match suffix {
        "w" => Cow::Borrowed(name),
        _ if suffix.starts_with("w.") => Cow::Owned(format!("{name}.{}", &suffix[2..])),
        _ => Cow::Borrowed(text),
    };
    let text = key.as_ref();
    let (_, ty) = text.split_once('.').unwrap_or((text, ""));
    if name.starts_with("vld") || name.starts_with("vst") {
        return Some(vec![instruction(memory::assemble(
            cx, req, name, ty, predicated,
        )?)]);
    }
    let mut parser = Parser { cx, suffixes: &[] };
    let ops = parser.parse_list(&mut req.cursor(), text)?;
    if let Some(op) = ops.iter().find(|op| op.writeback) {
        cx.error(op.span, "unexpected writeback on a vector operand");
        return None;
    }
    let word = if let Some(letters) = name.strip_prefix("vpst") {
        if !ops.is_empty() || !ty.is_empty() || predicated {
            cx.error(span, "VPST takes no type or operands");
            return None;
        }
        0xfe31_0f4d | start_predicate(cx, span, letters)?
    } else if let Some(letters) = name.strip_prefix("vpt") {
        compare(cx, span, ty, &ops)? | start_predicate(cx, span, letters)?
    } else if name == "vcmp" {
        compare(cx, span, ty, &ops)?
    } else if let [dest, imm] = ops.as_slice()
        && let Some(class) = moves::class(name)
        && imm.vec().is_none()
    {
        moves::immediate(cx, class, ty, dest, imm)?
    } else {
        regular(cx, span, name, ty, text, &ops)?
    };
    Some(vec![instruction(word)])
}

#[derive(Clone, Copy)]
enum Field {
    Qd,
    Qn,
    Qm,
    Qnm,
    Rd,
    Rn,
    Rm,
    EvenD,
    EvenN,
    OddH,
    OddM,
    Stride,
    RotateAdd,
    RotateAddFp,
    RotateMla,
    RotateMul,
    Left(u32),
    Right(u32),
    Widen(u32),
    Full(u32),
    Narrow(u32),
    Fraction(u32),
    Carry,
}

struct Form(&'static str, u32, &'static [Field]);

impl Field {
    fn accepts(self, cx: &AsmCtx<'_>, op: &Operand) -> bool {
        use Field::*;
        match self {
            Qd | Qn | Qm | Qnm => op.vec().is_some_and(|v| v.kind == VecKind::Q),
            Rd | Rn | Rm | EvenD | EvenN | OddH | OddM => op.reg().is_some(),
            // Full-width widening shifts have a separate encoding.
            Full(width) => op.imm().and_then(|e| cx.constant(e)) == Some(width.into()),
            _ => op.imm().is_some(),
        }
    }

    fn encode(self, cx: &mut AsmCtx<'_>, op: &Operand) -> Option<u32> {
        use Field::*;
        Some(match self {
            Qd => q(cx, op)? << 13,
            Qn => q(cx, op)? << 17,
            Qm => q(cx, op)? << 1,
            Qnm => {
                let n = q(cx, op)?;
                (n << 17) | (n << 1)
            }
            Rd => core(cx, op)? << 12,
            Rn => core(cx, op)? << 16,
            Rm => core(cx, op)?,
            EvenD => even(cx, op)? << 12,
            EvenN => even(cx, op)? << 16,
            OddH => (odd(cx, op)? >> 1) << 20,
            OddM => odd(cx, op)? & !1,
            Stride => match encode::imm_of(cx, op)? {
                1 => 0,
                2 => 1,
                4 => 1 << 7,
                8 => (1 << 7) | 1,
                _ => {
                    cx.error(op.span, "expected an increment of 1, 2, 4 or 8");
                    return None;
                }
            },
            RotateAdd | RotateAddFp => {
                let bit = if matches!(self, RotateAdd) { 12 } else { 24 };
                match encode::imm_of(cx, op)? {
                    90 => 0,
                    270 => 1 << bit,
                    _ => {
                        cx.error(op.span, "expected a rotation of 90 or 270 degrees");
                        return None;
                    }
                }
            }
            RotateMla | RotateMul => {
                let angle = encode::imm_of(cx, op)?;
                if !matches!(angle, 0 | 90 | 180 | 270) {
                    cx.error(op.span, "expected a rotation of 0, 90, 180 or 270 degrees");
                    return None;
                }
                let turns = angle as u32 / 90;
                if matches!(self, RotateMla) {
                    turns << 23
                } else {
                    (turns & 1) | ((turns & 2) << 11)
                }
            }
            Left(n) => (n + amount(cx, op, 0, n - 1)?) << 16,
            Right(n) => (2 * n - amount(cx, op, 1, n)?) << 16,
            Widen(n) => (n + amount(cx, op, 1, n)?) << 16,
            Full(_) => 0,
            Narrow(n) => (n - amount(cx, op, 1, n / 2)?) << 16,
            Fraction(n) => (64 - amount(cx, op, 1, n)?) << 16,
            Carry => (amount(cx, op, 1, 32)? & 31) << 16,
        })
    }
}

fn amount(cx: &mut AsmCtx<'_>, op: &Operand, lo: u32, hi: u32) -> Option<u32> {
    let value = encode::imm_of(cx, op)?;
    if !(i64::from(lo)..=i64::from(hi)).contains(&value) {
        cx.error(
            op.span,
            format!("expected an immediate in the range {lo} to {hi}"),
        );
        return None;
    }
    Some(value as u32)
}

fn forms(name: &str) -> &'static [Form] {
    let i = table::FORMS.partition_point(|f| f.0 < name);
    let tail = &table::FORMS[i..];
    &tail[..tail.partition_point(|f| f.0 == name)]
}

fn regular(
    cx: &mut AsmCtx<'_>,
    span: Span,
    name: &str,
    ty: &str,
    text: &str,
    ops: &[Operand],
) -> Option<u32> {
    let mut key = Cow::Borrowed(text);
    if !ty.contains('.') && insn::neon_types(ty) {
        match name {
            "vand" | "vorr" | "vorn" | "vbic" | "veor" | "vpsel" | "vmov" | "vmvn" => {
                key = Cow::Borrowed(name);
            }
            "vshl"
                if ops.last().is_some_and(|op| op.imm().is_some())
                    && ty.starts_with(['s', 'u']) =>
            {
                key = Cow::Owned(format!("vshl.i{}", &ty[1..]));
            }
            "vbrsr" | "vdup" | "vrev16" | "vrev32" | "vrev64" | "vsli" | "vsri" => {
                let size = ty.trim_start_matches(['i', 's', 'u', 'p', 'f']);
                key = Cow::Owned(format!("{name}.{size}"));
            }
            _ => {}
        }
    }
    let mut candidates = forms(&key);
    if candidates.is_empty()
        && let Some(size) = ty.strip_prefix(['s', 'u'])
    {
        candidates = forms(&format!("{name}.i{size}"));
    }
    let short = ops.len() == 2
        && matches!(
            name,
            "vabd"
                | "vadd"
                | "vand"
                | "vbic"
                | "veor"
                | "vfma"
                | "vfms"
                | "vhadd"
                | "vhsub"
                | "vmax"
                | "vmaxnm"
                | "vmin"
                | "vminnm"
                | "vmla"
                | "vmul"
                | "vorn"
                | "vorr"
                | "vqadd"
                | "vqdmulh"
                | "vqrdmlah"
                | "vqrdmulh"
                | "vqrshl"
                | "vqshl"
                | "vqsub"
                | "vrhadd"
                | "vrshl"
                | "vshl"
                | "vshr"
                | "vrshr"
                | "vqshlu"
                | "vsli"
                | "vsri"
                | "vsub"
        );
    for Form(key, base, fields) in candidates {
        let abbreviated = short && fields.len() == 3;
        if fields.len() != ops.len() + usize::from(abbreviated) {
            continue;
        }
        // The two-operand form reuses the destination as the first source.
        let arg = |i: usize| &ops[i - usize::from(abbreviated && i != 0)];
        if !fields
            .iter()
            .enumerate()
            .all(|(i, f)| f.accepts(cx, arg(i)))
        {
            continue;
        }
        if key.contains(".f") {
            check_fp(cx, span)?;
        }
        let mut word = *base;
        for (i, field) in fields.iter().enumerate() {
            word |= field.encode(cx, arg(i))?;
        }
        if name == "vrev64"
            || (key.ends_with("32")
                && matches!(
                    name,
                    "vmullb" | "vmullt" | "vqdmullb" | "vqdmullt" | "vcmul"
                ))
        {
            let dest = arg(0).vec();
            if ops[1..].iter().any(|op| op.vec() == dest) {
                cx.error(span, "the destination must differ from the vector sources");
                return None;
            }
        }
        if key.ends_with("32") && matches!(name, "vcadd" | "vhcadd") && arg(0).vec() == arg(2).vec()
        {
            cx.error(
                span,
                "the destination must differ from the last vector source",
            );
            return None;
        }
        return Some(word);
    }
    cx.error(
        span,
        format!("invalid MVE operands or element type for `{text}`"),
    );
    None
}
