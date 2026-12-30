//! HD64180 / Z180 additions on the ED page. See the Zilog Z180 MPU
//! User Manual, instruction summary and I/O instructions.

use super::*;

const FIXED: &[(&str, u8)] = &[
    ("slp", 0x76),
    ("otim", 0x83),
    ("otdm", 0x8b),
    ("otimr", 0x93),
    ("otdmr", 0x9b),
];

pub(crate) fn is_mnemonic(name: &str) -> bool {
    FIXED.iter().any(|(m, _)| *m == name)
        || matches!(name, "mlt" | "mult" | "in0" | "out0" | "tst" | "tstio")
        || (super::is_mnemonic(name) && !matches!(name, "sll" | "sli" | "sl1"))
}

pub(crate) fn assemble(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    m: &str,
) -> Option<Vec<Variant>> {
    let span = insn.span;
    if let Some((_, op)) = FIXED.iter().find(|(name, _)| *name == m) {
        if insn.operands.is_empty() {
            return Enc::op(&[PREFIX_ED, *op]).done();
        }
        return common::bad_operands(cx, span, m);
    }
    if !is_mnemonic(m) {
        return common::unknown(cx, insn.mnemonic_span, "Z180", m);
    }
    if nullary(m).is_some() {
        return super::assemble_common(cx, insn, m, false);
    }
    let args = parse_args(cx, insn)?;
    if args
        .iter()
        .any(|a| slot_of(a).is_some_and(|s| s.half.is_some()))
    {
        return common::bad_operands(cx, span, m);
    }
    let reg = |a: &Arg| a.name.as_deref().and_then(r8_of);
    let (op, data) = match (m, args.as_slice()) {
        ("mlt" | "mult", [a]) => {
            let Some((None, p)) = a.wide(&RP) else {
                return common::bad_operands(cx, span, m);
            };
            (0x4c | p << 4, None)
        }
        ("in0" | "out0", [d, s]) => {
            let (r, port) = if m == "in0" { (d, s) } else { (s, d) };
            let (Some(field), Some(Mem::Addr(e))) = (reg(r), &port.mem) else {
                return common::bad_operands(cx, span, m);
            };
            (field << 3 | u8::from(m == "out0"), Some((*e, port.span)))
        }
        ("tst", [a, _]) if !a.is("a") => return common::bad_operands(cx, span, m),
        ("tst", [a] | [_, a]) => {
            if let Some(e) = a.expr {
                (0x64, Some((e, a.span)))
            } else if let Some(slot) = slot_of(a).filter(|s| s.prefix().is_none()) {
                (0x04 | slot.field << 3, None)
            } else {
                return common::bad_operands(cx, span, m);
            }
        }
        ("tstio", [a]) if a.expr.is_some() => (0x74, a.expr.map(|e| (e, a.span))),
        ("mlt" | "mult" | "in0" | "out0" | "tst" | "tstio", _) => {
            return common::bad_operands(cx, span, m);
        }
        // The undocumented Z80 ED 70/71 slots are not I/O forms here.
        ("in", [_]) => return common::bad_operands(cx, span, m),
        ("in", [r, _]) if reg(r).is_none() => return common::bad_operands(cx, span, m),
        ("out", [_, r]) if reg(r).is_none() => return common::bad_operands(cx, span, m),
        (_, args) => return encode(cx, insn, m, args, false),
    };
    let mut enc = Enc::op(&[PREFIX_ED, op]);
    if let Some((e, span)) = data {
        if m == "tst" || m == "tstio" {
            enc.imm8(e, span);
        } else {
            enc.addr8(e, span);
        }
    }
    enc.done()
}
