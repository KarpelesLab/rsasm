//! MC6809 and its compatible extensions. Page 2 and page 3 are selected
//! by prebytes 10 and 11. The HD6309 and Turbo9 reuse some of the same
//! slots for different instructions, so each extension is gated separately.
use super::*;
use crate::lexer::{Punct, Token};
use crate::source::Span;

fn simple(cpu: Cpu, n: &str) -> Option<u16> {
    if let Some(code) = accumulator(n) {
        return Some(code);
    }
    Some(match n {
        "nop" => 0x12,
        "sync" => 0x13,
        "daa" => 0x19,
        "sex" => 0x1d,
        "rts" => 0x39,
        "abx" => 0x3a,
        "rti" => 0x3b,
        "mul" => 0x3d,
        "swi" => 0x3f,
        "swi2" => 0x103f,
        "swi3" => 0x113f,
        "sexw" if cpu == Hd6309 => 0x14,
        "pshsw" if cpu == Hd6309 => 0x1038,
        "pulsw" if cpu == Hd6309 => 0x1039,
        "pshuw" if cpu == Hd6309 => 0x103a,
        "puluw" if cpu == Hd6309 => 0x103b,
        "emul" if cpu == Turbo9 => 0x14,
        "emuls" if cpu == Turbo9 => 0x15,
        "idiv" if cpu == Turbo9 => 0x18,
        "idivs" if cpu == Turbo9 => 0x1018,
        "ediv" if cpu == Turbo9 => 0x1014,
        "edivs" if cpu == Turbo9 => 0x1015,
        "fdiv" if cpu == Turbo9 => 0x1019,
        _ if cpu == Hd6309 => {
            let stem = n.strip_suffix(['d', 'w', 'e', 'f'])?;
            let low = unary(stem)?;
            match n.as_bytes().last()? {
                b'd' => 0x1040 | low,
                b'w' if !matches!(low, 0 | 7 | 8) => 0x1050 | low,
                r @ (b'e' | b'f') if matches!(low, 3 | 10 | 12 | 13 | 15) => {
                    (if *r == b'e' { 0x1140 } else { 0x1150 }) | low
                }
                _ => return None,
            }
        }
        _ => return None,
    })
}

fn modes(cpu: Cpu, n: &str) -> Option<Modes> {
    if let Some(low) = unary(n).or((n == "jmp").then_some(14)) {
        return Some(Modes {
            imm: None,
            direct: Some(low),
            indexed: Some(0x60 | low),
            extended: Some(0x70 | low),
        });
    }
    if let Some(base) = alu(n) {
        return Some(Modes::row(base, u8::from(base & 15 != 7)));
    }
    let imm = |op| {
        Some(Modes {
            imm: Some((op, 1)),
            ..Default::default()
        })
    };
    let indexed = |op| {
        Some(Modes {
            indexed: Some(op),
            ..Default::default()
        })
    };
    let hd = cpu == Hd6309;
    let (base, width) = match n {
        "leax" => return indexed(0x30),
        "leay" => return indexed(0x31),
        "leas" => return indexed(0x32),
        "leau" => return indexed(0x33),
        "orcc" => return imm(0x1a),
        "andcc" => return imm(0x1c),
        "cwai" => return imm(0x3c),
        "subd" => (0x83, 2),
        "cmpx" | "cpx" => (0x8c, 2),
        "jsr" => (0x8d, 0),
        "ldx" => (0x8e, 2),
        "stx" => (0x8f, 0),
        "addd" => (0xc3, 2),
        "ldd" => (0xcc, 2),
        "std" => (0xcd, 0),
        "ldu" => (0xce, 2),
        "stu" => (0xcf, 0),
        "cmpd" | "cpd" => (0x1083, 2),
        "cmpy" | "cpy" => (0x108c, 2),
        "ldy" => (0x108e, 2),
        "sty" => (0x108f, 0),
        "lds" => (0x10ce, 2),
        "sts" => (0x10cf, 0),
        "cmpu" => (0x1183, 2),
        "cmps" => (0x118c, 2),
        "bitmd" if hd => return imm(0x113c),
        "ldmd" if hd => return imm(0x113d),
        "ldq" if hd => {
            return Some(Modes {
                imm: Some((0xcd, 4)),
                ..Modes::row(0x10cc, 0)
            });
        }
        _ if hd => match n {
            "subw" => (0x1080, 2),
            "cmpw" => (0x1081, 2),
            "sbcd" => (0x1082, 2),
            "andd" => (0x1084, 2),
            "bitd" => (0x1085, 2),
            "ldw" => (0x1086, 2),
            "stw" => (0x1087, 0),
            "eord" => (0x1088, 2),
            "adcd" => (0x1089, 2),
            "ord" => (0x108a, 2),
            "addw" => (0x108b, 2),
            "stq" => (0x10cd, 0),
            "sube" => (0x1180, 1),
            "cmpe" => (0x1181, 1),
            "lde" => (0x1186, 1),
            "ste" => (0x1187, 0),
            "adde" => (0x118b, 1),
            "divd" => (0x118d, 1),
            "divq" => (0x118e, 2),
            "muld" => (0x118f, 2),
            "subf" => (0x11c0, 1),
            "cmpf" => (0x11c1, 1),
            "ldf" => (0x11c6, 1),
            "stf" => (0x11c7, 0),
            "addf" => (0x11cb, 1),
            _ => return None,
        },
        _ => return None,
    };
    Some(Modes::row(base, width))
}

fn branch_form(n: &str) -> Option<(u16, u8)> {
    Some(match n {
        "bsr" => (0x8d, 1),
        "lbra" => (0x16, 2),
        "lbsr" => (0x17, 2),
        _ if n.starts_with('l') => (0x1000 | branch(&n[1..])?, 2),
        _ => (branch(n)?, 1),
    })
}

const REG_OPS: [&str; 8] = [
    "addr", "adcr", "subr", "sbcr", "andr", "orr", "eorr", "cmpr",
];
const BIT_OPS: [&str; 8] = [
    "band", "biand", "bor", "bior", "beor", "bieor", "ldbt", "stbt",
];
const MASK_OPS: [&str; 4] = ["oim", "aim", "eim", "tim"];

pub(super) fn is_mnemonic(n: &str) -> bool {
    simple(Hd6309, n).is_some()
        || simple(Turbo9, n).is_some()
        || modes(Hd6309, n).is_some()
        || branch_form(n).is_some()
        || REG_OPS.contains(&n)
        || BIT_OPS.contains(&n)
        || MASK_OPS.contains(&n)
        || matches!(
            n,
            "exg" | "tfr" | "pshs" | "pshu" | "puls" | "pulu" | "tfm" | "setdp"
        )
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
    if let Some((code, width)) = branch_form(n) {
        return jump(cx, insn, code, width);
    }
    if let Some(m) = modes(cpu, n) {
        return index::address(cx, cpu, insn.operands, insn.span, m);
    }
    if let Some(i) = ["pshs", "puls", "pshu", "pulu"]
        .iter()
        .position(|&s| s == n)
    {
        return stack(cx, insn, 0x34 + i as u16, i >= 2);
    }
    if matches!(n, "tfr" | "exg") {
        return pair(cpu, cx, insn, if n == "tfr" { 0x1f } else { 0x1e });
    }
    if cpu == Hd6309 {
        if let Some(i) = REG_OPS.iter().position(|&s| s == n) {
            return pair(cpu, cx, insn, 0x1030 + i as u16);
        }
        if let Some(i) = BIT_OPS.iter().position(|&s| s == n) {
            return bit(cx, insn, 0x1130 + i as u16);
        }
        if let Some(i) = MASK_OPS.iter().position(|&s| s == n) {
            return mask(cx, insn, [1, 2, 5, 11][i]);
        }
        if n == "tfm" {
            return tfm(cx, insn);
        }
    }
    unknown(cx, insn.mnemonic_span, cpu.name(), n)
}

pub(super) fn stack(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    code: u16,
    user: bool,
) -> Option<Vec<Variant>> {
    let mut v = opcode(code);
    if let Some(t) = hash(insn.operands) {
        data(&mut v, expr_of(cx, t, insn.span)?, 1, insn.span);
        return Some(vec![v]);
    }
    let mut mask = 0;
    for r in operands(insn.operands) {
        let bits = match sole_ident(cx, r).as_deref() {
            Some("cc" | "ccr") => 1,
            Some("a") => 2,
            Some("b") => 4,
            Some("d") => 6,
            Some("dp") => 8,
            Some("x") => 16,
            Some("y") => 32,
            Some("u") if !user => 64,
            Some("s" | "sp") if user => 64,
            Some("pc") => 128,
            _ => {
                cx.error(span_of(r, insn.span), "invalid register for this stack");
                return None;
            }
        };
        if bits & mask != 0 {
            cx.error(span_of(r, insn.span), "duplicate register in stack list");
            return None;
        }
        mask |= bits;
    }
    if mask == 0 {
        cx.error(insn.span, "expected a register list");
        return None;
    }
    v.bytes.push(mask);
    Some(vec![v])
}

fn reg(cpu: Cpu, cx: &mut AsmCtx<'_>, t: &[Token], span: Span) -> Option<u8> {
    let hd = cpu == Hd6309;
    Some(match sole_ident(cx, t).as_deref() {
        Some("d") => 0,
        Some("x") => 1,
        Some("y") => 2,
        Some("u") => 3,
        Some("s" | "sp") => 4,
        Some("pc") => 5,
        Some("w") if hd => 6,
        Some("v") if hd => 7,
        Some("a") => 8,
        Some("b") => 9,
        Some("cc" | "ccr") => 10,
        Some("dp") => 11,
        Some("zero" | "z") if hd => 12,
        None if hd && matches!(t,[tok] if matches!(tok.kind,crate::lexer::TokKind::Int(0))) => 12,
        Some("e") if hd => 14,
        Some("f") if hd => 15,
        _ => {
            cx.error(span_of(t, span), "invalid transfer register");
            return None;
        }
    })
}

fn pair(cpu: Cpu, cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, code: u16) -> Option<Vec<Variant>> {
    let parts = operands(insn.operands);
    let [from, to] = parts.as_slice() else {
        cx.error(insn.span, "expected two registers");
        return None;
    };
    let source = reg(cpu, cx, from, insn.span)?;
    let dest = reg(cpu, cx, to, insn.span)?;
    if cpu != Hd6309 && (source ^ dest) & 8 != 0 {
        cx.error(insn.span, "register widths do not match");
        return None;
    }
    let mut v = opcode(code);
    v.bytes.push(source << 4 | dest);
    Some(vec![v])
}

fn tfm(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>> {
    let mut post = 0;
    let mut steps = vec![];
    for t in operands(insn.operands) {
        let (r, step) = match t {
            [r, p] if p.is_punct(Punct::Plus) => (std::slice::from_ref(r), 1),
            [r, m] if m.is_punct(Punct::Minus) => (std::slice::from_ref(r), -1),
            _ => (t, 0),
        };
        let id = reg(Hd6309, cx, r, insn.span)?;
        if id > 4 {
            return bad_operands(cx, insn.span, "tfm");
        }
        steps.push(step);
        post = post << 4 | id;
    }
    let code = match steps.as_slice() {
        [1, 1] => 0x1138,
        [-1, -1] => 0x1139,
        [1, 0] => 0x113a,
        [0, 1] => 0x113b,
        _ => return bad_operands(cx, insn.span, "tfm"),
    };
    let mut v = opcode(code);
    v.bytes.push(post);
    Some(vec![v])
}

fn bit(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, code: u16) -> Option<Vec<Variant>> {
    let parts = operands(insn.operands);
    let [r, src, dst, address] = parts.as_slice() else {
        cx.error(
            insn.span,
            "expected register,source bit,destination bit,address",
        );
        return None;
    };
    let mut post = match sole_ident(cx, r).as_deref() {
        Some("cc" | "ccr") => 0,
        Some("a") => 1,
        Some("b") => 2,
        _ => {
            cx.error(insn.span, "bit transfer requires CC, A or B");
            return None;
        }
    };
    for t in [src, dst] {
        let e = expr_of(cx, t, insn.span)?;
        let Some(value @ 0..=7) = cx.constant(e) else {
            cx.error(span_of(t, insn.span), "bit number must be 0 through 7");
            return None;
        };
        post = post << 3 | value as u8;
    }
    let mut v = opcode(code);
    v.bytes.push(post);
    let (want, t) = size(address);
    if want == Size::Long {
        cx.error(insn.span, "bit transfer requires a direct address");
        return None;
    }
    let e = expr_of(cx, t, insn.span)?;
    // Bit transfers are direct-only. A byte literal already denotes the
    // offset, while full addresses must be on the selected direct page.
    field(&mut v, e, direct_field(cx, e, true), insn.span);
    Some(vec![v])
}

/// OIM/AIM/EIM/TIM place the mask immediately after the opcode, before
/// the address postbyte. Insert it into every candidate and shift fixups.
fn mask(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, low: u16) -> Option<Vec<Variant>> {
    let mut cur = insn.cursor();
    if cur.eat_punct(Punct::Hash).is_none() {
        cx.error(insn.span, "expected an immediate mask");
        return None;
    }
    let mask = cx.expr_parser().parse(&mut cur)?;
    if cur.eat_punct(Punct::Comma).is_none() {
        cx.error(insn.span, "expected comma before address");
        return None;
    }
    let modes = Modes {
        imm: None,
        direct: Some(low),
        indexed: Some(0x60 | low),
        extended: Some(0x70 | low),
    };
    let mut variants = index::address(cx, Hd6309, cur.rest(), insn.span, modes)?;
    for v in &mut variants {
        v.bytes.insert(1, 0);
        for f in &mut v.fixups {
            f.offset += 1;
        }
        v.fixups.push(crate::section::Fixup {
            offset: 1,
            expr: mask,
            kind: crate::section::FixupKind::data(1),
            span: insn.span,
        });
    }
    Some(variants)
}
