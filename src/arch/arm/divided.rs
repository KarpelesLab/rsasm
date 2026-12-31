//! The original ARM and Thumb grammars selected by `.syntax divided`.

use super::insn::{self, AL, Mnem, Resolved, Width};
use super::operand::OperandKind;
use super::{Insn, cpu_data, thumb};
use crate::arch::AsmCtx;

fn lookup(name: &str) -> Option<Resolved> {
    insn::resolve(match name {
        "ldsb" => "ldrsb",
        "ldsh" => "ldrsh",
        "cmps" => "cmp",
        "cmns" => "cmn",
        "tsts" => "tst",
        "teqs" => "teq",
        _ => name,
    })
}

/// Some A32 mnemonics place a condition after the first three
/// letters, before the flag, transfer size, or addressing mode.
pub(super) fn resolve(text: &str) -> Option<Resolved> {
    if let Some(r) = lookup(text) {
        if r.cond_written
            && let Some(base) = text.get(..text.len().checked_sub(2)?)
            && cpu_data::DIVIDED_INFIX.binary_search(&base).is_ok()
        {
            return None;
        }
        return Some(r);
    }
    let (head, tail) = text.split_at_checked(3)?;
    let (cc, suffix) = tail.split_at_checked(2)?;
    let cond = insn::condition(cc)?;
    let base = format!("{head}{suffix}");
    cpu_data::DIVIDED_INFIX.binary_search(&base.as_str()).ok()?;
    let r = lookup(&base)?;
    Some(Resolved {
        cond,
        cond_written: true,
        ..r
    })
}

/// Shifted register / immediate operands in the original grammar
/// require an explicit prefix. Branch and literal targets, software
/// interrupts and MOVW/MOVT use other operand classes.
pub(super) fn needs_hash(stem: &str) -> bool {
    matches!(
        stem,
        "mov"
            | "mvn"
            | "add"
            | "sub"
            | "adc"
            | "sbc"
            | "rsb"
            | "rsc"
            | "and"
            | "eor"
            | "orr"
            | "orn"
            | "bic"
            | "cmp"
            | "cmn"
            | "tst"
            | "teq"
            | "asr"
            | "lsl"
            | "lsr"
            | "ror"
            | "ubfx"
            | "sbfx"
            | "bfi"
            | "bfc"
    )
}

/// The original Thumb grammar requests the narrow, implicitly
/// flag-setting operation on low registers. Instructions introduced
/// with only a wide encoding can still use their own grammar.
pub(super) fn thumb_options(cx: &mut AsmCtx<'_>, ins: &mut Insn<'_>) -> Option<()> {
    use Mnem::*;
    if ins.cond != AL && ins.mnem != B {
        cx.error(
            ins.span,
            "only a branch may take a Thumb condition in divided syntax",
        );
        return None;
    }
    // Thumb's 16-bit negate has its own mnemonic in the divided
    // grammar. An explicit RSBS instead requests the Thumb-2 form.
    if ins.mnem == Rsb {
        ins.width = Width::Wide;
    }
    let narrow = matches!(
        ins.mnem,
        Mov | Mvn
            | Add
            | Sub
            | Cmp
            | Cmn
            | Tst
            | Teq
            | Neg
            | And
            | Eor
            | Orr
            | Bic
            | Adc
            | Sbc
            | Lsl
            | Lsr
            | Asr
            | Ror
            | Mul
            | Ldr
            | Str
            | Ldrb
            | Strb
            | Ldrh
            | Strh
            | Ldrsb
            | Ldrsh
            | Ldm(_)
            | Stm(_)
            | Push
            | Pop
            | B
            | Adr
    );
    if narrow {
        if ins.set_flags && ins.mnem != Mov {
            cx.error(
                ins.span,
                "omit the flag-setting suffix in divided Thumb syntax",
            );
            return None;
        }
        if ins
            .ops
            .iter()
            .any(|op| matches!(op.kind, OperandKind::Shifted { .. }))
        {
            cx.error(
                ins.span,
                "shifted register operands require unified Thumb syntax",
            );
            return None;
        }
        ins.set_flags = thumb::implicit_flags(ins.mnem, ins.ops);
        // A literal load still permits the assembler to substitute
        // a wide move when loading into a low register.
        if let [rd, src] = ins.ops
            && matches!(src.kind, OperandKind::Literal(_))
        {
            if !matches!(rd.reg(), Some(0..=7)) {
                cx.error(rd.span, "a divided Thumb literal load needs a low register");
                return None;
            }
        } else {
            ins.width = Width::Narrow;
        }
    }
    Some(())
}
