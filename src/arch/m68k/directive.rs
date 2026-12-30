//! Processor and coprocessor state shared by successive 68k statements.

use super::{M68k, f, resolve_cpu};
use crate::arch::AsmCtx;
use crate::cursor::Cursor;
use crate::lexer::{Punct, TokKind};

pub(super) fn fopt(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) {
    let option = cur.advance();
    if !option
        .ident()
        .is_some_and(|n| cx.name(n).eq_ignore_ascii_case("id"))
        || cur.eat_punct(Punct::Eq).is_none()
    {
        cx.error(option.span, "expected `.fopt id=number`");
        cur.set_pos(cur.all().len());
        return;
    }
    if let Some(id) = coprocessor_id(cx, cur) {
        cx.state.private = id;
    }
}

fn coprocessor_id(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<u64> {
    let span = cur.remaining_span();
    let expr = cx.expr_parser().parse(cur)?;
    match cx.constant(expr) {
        Some(v @ 0..=7) => Some(v as u64),
        _ => {
            cx.error(
                span,
                "FPU coprocessor ID must be a constant from 0 through 7",
            );
            None
        }
    }
}

// Vasm FPU without an argument means ID 1. FPU 0 removes only an
// external unit. Integrated FPUs keep the processor's own instruction set.
pub(super) fn fpu(arch: &M68k, cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) {
    let span = cur.remaining_span();
    let id = if cur.at_end() {
        1
    } else if let Some(id) = coprocessor_id(cx, cur) {
        id
    } else {
        return;
    };
    let mut cpu = arch.selected(cx.state);
    if cpu.has(f::M68040 | f::M68060) || cpu.coldfire() {
        if id > 1 {
            cx.error(span, "the integrated FPU requires coprocessor ID 1");
            return;
        }
        if id != 0 && cpu.coldfire() && !cpu.has(f::CFLOAT) {
            cx.error(span, "the selected ColdFire CPU has no FPU");
            return;
        }
        if id == 0 {
            cpu.external &= !f::M68881;
        }
        cx.state.private = 1;
    } else if id == 0 {
        cpu.arch &= !f::M68881;
        cpu.external &= !f::M68881;
    } else {
        cx.state.private = id;
        cpu.arch |= f::M68881;
        cpu.external |= f::M68881;
    }
    M68k::set_cpu(cx.state, cpu);
}

fn model(cx: &AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<String> {
    match cur.advance().kind {
        TokKind::Int(n) => Some(n.to_string()),
        TokKind::Ident(n) | TokKind::BadNumber(n) => Some(cx.name(n).to_ascii_lowercase()),
        _ => None,
    }
}

fn unit(name: &str) -> Option<u32> {
    match name.strip_prefix("mc").unwrap_or(name) {
        "68881" | "68882" => Some(f::M68881),
        "68851" => Some(f::M68851),
        _ => None,
    }
}

// MRI CHIP names a CPU, optionally followed by /68881 or /68851.
// Vasm MACHINE names a CPU or adds one coprocessor to the current one.
pub(super) fn processor(arch: &M68k, cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>, chip: bool) {
    let span = cur.remaining_span();
    let Some(name) = model(cx, cur) else {
        cx.error(span, "expected a 68k processor name");
        return;
    };
    let previous = arch.selected(cx.state);
    let mut cpu = if !chip && let Some(bits) = unit(&name) {
        if previous.coldfire() {
            cx.error(span, "ColdFire cannot use a 68k external coprocessor");
            return;
        }
        let mut cpu = previous;
        cpu.external |= bits;
        cpu
    } else if let Some(mut cpu) = resolve_cpu(&name) {
        // A plain MACHINE 68020 has neither an external FPU nor MMU.
        // CHIP carries through the optional units of the initial target.
        let units = f::M68881 | f::M68851;
        if cpu.name != super::apollo::MODEL.name {
            cpu.arch &= !units;
        }
        cpu.external = if chip {
            previous.arch & units
        } else {
            previous.external
        };
        cpu
    } else {
        cx.error(span, format!("unknown 68k processor `{name}`"));
        return;
    };
    if cpu.coldfire() {
        cpu.external = 0;
    }
    while chip && cur.eat_punct(Punct::Slash).is_some() {
        let at = cur.peek().span;
        let Some(bits) = model(cx, cur).and_then(|n| unit(&n)) else {
            cx.error(at, "expected 68881, 68882 or 68851 after `/`");
            return;
        };
        cpu.external |= bits;
    }
    if !cur.at_end() {
        cx.error(
            cur.remaining_span(),
            "unexpected text after 68k processor selection",
        );
        cur.set_pos(cur.all().len());
        return;
    }
    if cpu.coldfire() && cpu.external != 0 {
        cx.error(span, "ColdFire cannot use a 68k external coprocessor");
        return;
    }
    if cpu.coldfire() || cpu.has(f::M68040 | f::M68060) {
        cx.state.private = 1;
    }
    cpu.arch |= cpu.external;
    M68k::set_cpu(cx.state, cpu);
}
