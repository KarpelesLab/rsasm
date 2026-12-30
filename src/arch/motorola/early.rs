//! M6800/6801 instruction matrix and the M68HC11 prebyte pages.
//! See Motorola M6800 Programming Reference Manual, M6801 Reference
//! Manual and M68HC11RM, Appendix A (individual instruction descriptions).
use super::*;
use crate::lexer::Token;
use crate::section::FixupKind;
use crate::source::Span;

#[rustfmt::skip]
fn simple(cpu: Cpu, n: &str) -> Option<u16> {
    if let Some(op) = accumulator(n) { return Some(op); }
    let later = cpu != M6800;
    let hc = cpu == Hc11;
    Some(match n {
        "nop" => 0x01, "idiv" if hc => 0x02, "fdiv" if hc => 0x03,
        "lsrd" if later => 0x04, "asld" | "lsld" if later => 0x05,
        "tap" => 0x06, "tpa" => 0x07, "inx" => 0x08, "dex" => 0x09,
        "clv" => 0x0a, "sev" => 0x0b, "clc" => 0x0c, "sec" => 0x0d,
        "cli" => 0x0e, "sei" => 0x0f, "sba" => 0x10, "cba" => 0x11,
        "tab" => 0x16, "tba" => 0x17, "daa" => 0x19, "aba" => 0x1b,
        "tsx" => 0x30, "ins" => 0x31, "pula" => 0x32, "pulb" => 0x33,
        "des" => 0x34, "txs" => 0x35, "psha" => 0x36, "pshb" => 0x37,
        "pulx" if later => 0x38, "rts" => 0x39, "abx" if later => 0x3a,
        "rti" => 0x3b, "pshx" if later => 0x3c, "mul" if later => 0x3d,
        "wai" => 0x3e, "swi" => 0x3f,
        "test" if hc => 0x00, "stop" if hc => 0xcf, "xgdx" if hc => 0x8f,
        "iny" if hc => 0x1808, "dey" if hc => 0x1809,
        "tsy" if hc => 0x1830, "tys" if hc => 0x1835, "puly" if hc => 0x1838,
        "aby" if hc => 0x183a, "pshy" if hc => 0x183c, "xgdy" if hc => 0x188f,
        _ => return None,
    })
}

fn forms(cpu: Cpu, n: &str) -> Option<Modes> {
    if let Some(slot) = unary(n).or((n == "jmp").then_some(14)) {
        return Some(Modes {
            indexed: Some(0x60 | slot),
            extended: Some(0x70 | slot),
            ..Default::default()
        });
    }
    if let Some(op) = alu(n) {
        return Some(Modes::row(op, u8::from(op & 15 != 7)));
    }
    let later = cpu != M6800;
    let (base, width) = match n {
        "cpx" | "cmpx" => (0x8c, 2),
        "lds" => (0x8e, 2),
        "sts" => (0x8f, 0),
        "ldx" => (0xce, 2),
        "stx" => (0xcf, 0),
        "subd" if later => (0x83, 2),
        "addd" if later => (0xc3, 2),
        "ldd" if later => (0xcc, 2),
        "std" if later => (0xcd, 0),
        "cpd" | "cmpd" if cpu == Hc11 => (0x1a83, 2),
        "cpy" | "cmpy" if cpu == Hc11 => (0x188c, 2),
        "ldy" if cpu == Hc11 => (0x18ce, 2),
        "sty" if cpu == Hc11 => (0x18cf, 0),
        // Direct JSR was introduced by the 6801.
        "jsr" => {
            return Some(Modes {
                direct: later.then_some(0x9d),
                indexed: Some(0xad),
                extended: Some(0xbd),
                imm: None,
            });
        }
        _ => return None,
    };
    Some(Modes::row(base, width))
}

pub(super) fn is_mnemonic(n: &str) -> bool {
    simple(Hc11, n).is_some()
        || forms(Hc11, n).is_some()
        || branch(n).is_some()
        || matches!(n, "bsr" | "bset" | "bclr" | "brset" | "brclr")
}

pub(super) fn assemble(
    cpu: Cpu,
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    n: &str,
) -> Option<Vec<Variant>> {
    if let Some(code) = simple(cpu, n) {
        return implied(cx, insn, code);
    }
    if let Some(code) = branch(n).or((n == "bsr").then_some(0x8d))
        && !(n == "brn" && cpu == M6800)
    {
        return jump(cx, insn, code, 1);
    }
    if cpu == Hc11 && matches!(n, "bset" | "bclr" | "brset" | "brclr") {
        return bit(cx, insn, n);
    }
    let Some(modes) = forms(cpu, n) else {
        return unknown(cx, insn.mnemonic_span, cpu.name(), n);
    };
    let parts = operands(insn.operands);
    match parts.as_slice() {
        [t] => memory(cx, t, insn.span, modes),
        [offset, index] => {
            let y = index_y(cpu, cx, index, insn.span)?;
            let Some(op) = modes.indexed else {
                return bad_operands(cx, insn.span, n);
            };
            // HC11: the register being compared/loaded and the index
            // register are independent. Mixed X/Y forms use pages 3 and 4.
            let prefix = match (op, y) {
                (0x18ac | 0x18ee | 0x18ef, false) => 0x1a00,
                (0xac | 0xee | 0xef | 0x1aa3, true) => 0xcd00,
                (_, true) => 0x1800,
                (_, false) => op & 0xff00,
            };
            let mut v = opcode(prefix | (op & 255));
            displacement(cx, &mut v, offset, insn.span)?;
            Some(vec![v])
        }
        _ => bad_operands(cx, insn.span, n),
    }
}

fn index_y(cpu: Cpu, cx: &mut AsmCtx<'_>, t: &[Token], span: Span) -> Option<bool> {
    match sole_ident(cx, t).as_deref() {
        Some("x") => Some(false),
        Some("y") if cpu == Hc11 => Some(true),
        _ => {
            cx.error(
                span_of(t, span),
                if cpu == Hc11 {
                    "expected index register X or Y"
                } else {
                    "expected index register X"
                },
            );
            None
        }
    }
}

fn displacement(cx: &mut AsmCtx<'_>, v: &mut Variant, t: &[Token], span: Span) -> Option<()> {
    if t.is_empty() {
        v.bytes.push(0);
    } else {
        field(
            v,
            expr_of(cx, t, span)?,
            FixupKind::data(1).with_limits(0, 255),
            span_of(t, span),
        );
    }
    Some(())
}

/// Motorola's HC11 examples use spaces between the address, mask and
/// destination. Also accept comma-separated operands with an optional #.
fn bit(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, n: &str) -> Option<Vec<Variant>> {
    let branch = n.starts_with("br");
    let mut parts = operands(insn.operands);
    let count = 2 + usize::from(branch);
    if parts.len() < count
        || parts
            .iter()
            .any(|p| p.len() > 1 && matches!(sole_ident(cx, &p[..1]).as_deref(), Some("x" | "y")))
    {
        parts = insn
            .operands
            .split(|t| t.is_punct(crate::lexer::Punct::Comma))
            .flat_map(|part| {
                let mut fields = Vec::new();
                let mut start = 0;
                for (i, tok) in part.iter().enumerate().skip(1) {
                    if tok.preceded_by_space && !part[i - 1].is_punct(crate::lexer::Punct::Hash) {
                        fields.push(&part[start..i]);
                        start = i;
                    }
                }
                fields.push(&part[start..]);
                fields
            })
            .collect();
    }
    let clear = u16::from(n.ends_with("clr"));
    let mut v = if parts.len() == count + 1 {
        let y = index_y(Hc11, cx, parts[1], insn.span)?;
        let mut v =
            opcode((if y { 0x1800 } else { 0 }) | (if branch { 0x1e } else { 0x1c }) | clear);
        displacement(cx, &mut v, parts[0], insn.span)?;
        v
    } else if parts.len() == count {
        let mut v = opcode((if branch { 0x12 } else { 0x14 }) | clear);
        let (want, t) = size(parts[0]);
        if want == Size::Long {
            return bad_operands(cx, insn.span, n);
        }
        field(&mut v, expr_of(cx, t, insn.span)?, page(0), insn.span);
        v
    } else {
        return bad_operands(cx, insn.span, n);
    };
    let mask = parts[parts.len() - 1 - usize::from(branch)];
    data(
        &mut v,
        immediate(cx, hash(mask).unwrap_or(mask), insn.span)?,
        1,
        insn.span,
    );
    if branch {
        relative(&mut v, expr_of(cx, parts.last()?, insn.span)?, 1, insn.span);
    }
    Some(vec![v])
}
