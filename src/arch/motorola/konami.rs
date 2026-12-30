//! Konami-2 (052001) and later 052526/053248 chips. These use the 6809
//! register set but different opcodes and a distinct postbyte format.
use super::*;
use crate::section::FixupKind;

enum Op {
    Simple(u16),
    Fixed(u16, &'static [&'static str]),
    Relative(u16, u8),
    Stack(u16),
    Pair(bool),
    Memory(Modes),
}

use Op::*;

/// Even direct and extended operands have a postbyte on this core. Treat
/// it as part of the opcode for the shared direct-page relaxation logic.
fn memory_op(code: u16, imm: Option<(u16, u8)>) -> Op {
    Memory(Modes {
        imm,
        direct: Some(code << 8 | 0xc4),
        extended: Some(code << 8 | 0x07),
        indexed: Some(code),
    })
}

#[rustfmt::skip]
fn op(n: &str, ext: bool) -> Option<Op> {
    let addr = |code| memory_op(code, None);
    let byte = |code| Memory(Modes { imm: Some((code, 1)), ..Default::default() });
    // Condition pairs occupy opposite halves of the branch block.
    let (short, long) = n.strip_prefix('l').map_or((n, false), |s| (s, true));
    if let Some(b) = branch(short) {
        let code = 0x60 | (b & 1) << 4 | (b & 14) >> 1;
        return Some(if long { Relative(code | 8, 2) } else { Relative(code, 1) });
    }
    if let Some(a) = alu(n) {
        let b = (a >> 6) & 1;
        let code = match a & 15 {
            6 => 0x10, 11 => 0x14, 9 => 0x18, 0 => 0x1c, 2 => 0x20, 4 => 0x24,
            5 => 0x28, 8 => 0x2c, 10 => 0x30, 1 => 0x34, 7 => return Some(addr(0x3a + b)),
            _ => return None,
        } + b;
        return Some(memory_op(code + 2, Some((code, 1))));
    }
    if let Some(low) = unary(n).or_else(|| accumulator(n).map(|code| code & 15)) {
        let base = match low {
            15 => 0x80, 3 => 0x83, 0 => 0x86, 12 => 0x89, 10 => 0x8c, 13 => 0x90,
            4 => 0x93, 6 => 0x96, 7 => 0x99, 8 => 0x9c, 9 => 0xa0, _ => return None,
        };
        return Some(if n.ends_with('a') { Simple(base) }
            else if n.ends_with('b') { Simple(base + 1) } else { addr(base + 2) });
    }
    let words = ["ldd", "ldx", "ldy", "ldu", "lds", "cmpd", "cmpx", "cmpy", "cmpu", "cmps", "addd", "subd"];
    if let Some(i) = words.iter().position(|&s| s == n) {
        let code = 0x40 + i as u16 * 2;
        return Some(memory_op(code + 1, Some((code, 2))));
    }
    Some(match n {
        "leax" => addr(8), "leay" => addr(9), "leau" => addr(10), "leas" => addr(11),
        "pshs" | "pushs" => Stack(12), "pshu" | "pushu" => Stack(13),
        "puls" | "pulls" => Stack(14), "pulu" | "pullu" => Stack(15),
        "setln" => memory_op(0x39, Some((0x38, 1))),
        "andcc" => byte(0x3c), "orcc" => byte(0x3d),
        "exg" => Pair(false), "tfr" => Pair(true),
        "std" => addr(0x58), "stx" => addr(0x59), "sty" => addr(0x5a),
        "stu" => addr(0x5b), "sts" => addr(0x5c),
        "rts" => Simple(0x8f), "rti" => Simple(0x9f),
        "lsrw" => addr(0xa3), "rorw" => addr(0xa4), "asrw" => addr(0xa5),
        "aslw" | "lslw" => addr(0xa6), "rolw" => addr(0xa7),
        "jmp" => addr(0xa8), "jsr" => addr(0xa9),
        "bsr" => Relative(0xaa, 1), "lbsr" => Relative(0xab, 2),
        "dbjnz" => Relative(0xac, 1), "dxjnz" => Relative(0xad, 1),
        "nop" => Simple(0xae), "abx" => Simple(0xb0), "daa" => Simple(0xb1),
        "sex" => Simple(0xb2), "mul" => Simple(0xb3), "mulxy" | "lmul" => Simple(0xb4),
        "divxb" | "divx" | "div" => Fixed(0xb5, &["x", "b"]),
        "bmove" => Fixed(0xb6, &["y","x","u"]), "move" => Fixed(0xb7, &["y","x","u"]),
        "absa" => Simple(0xcc), "absb" => Simple(0xcd), "absd" => Simple(0xce),
        _ if !ext => return None,
        "lsrdi" => byte(0xb8), "lsrwa" => addr(0xb9), "rordi" => byte(0xba), "rorwa" => addr(0xbb),
        "asrdi" => byte(0xbc), "asrwa" => addr(0xbd), "asldi" | "lsldi" => byte(0xbe),
        "aslwa" | "lslwa" => addr(0xbf), "roldi" => byte(0xc0), "rolwa" => addr(0xc1),
        "clrd" => Simple(0xc2), "clrw" => addr(0xc3), "negd" => Simple(0xc4), "negw" => addr(0xc5),
        "incd" => Simple(0xc6), "incw" => addr(0xc7), "decd" => Simple(0xc8), "decw" => addr(0xc9),
        "tstd" => Simple(0xca), "tstw" => addr(0xcb),
        "bset" => Fixed(0xcf, &["a","x","u"]), "bsetw" => Fixed(0xd0, &["d","x","u"]),
        _ => return None,
    })
}

pub(super) fn is_mnemonic(n: &str) -> bool {
    op(n, true).is_some()
}

pub(super) fn assemble(
    cpu: Cpu,
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    n: &str,
) -> Option<Vec<Variant>> {
    match op(n, cpu == KonamiExt) {
        Some(Simple(code)) => implied(cx, insn, code),
        Some(Fixed(code, regs)) => {
            if !insn.operands.is_empty() {
                let parts = operands(insn.operands);
                if parts.len() != regs.len()
                    || parts
                        .iter()
                        .zip(regs)
                        .any(|(p, &r)| sole_ident(cx, p).as_deref() != Some(r))
                {
                    cx.error(
                        insn.span,
                        format!("expected the implicit registers {}", regs.join(",")),
                    );
                    return None;
                }
            }
            Some(vec![opcode(code)])
        }
        Some(Relative(code, width)) => jump(cx, insn, code, width),
        Some(Stack(code)) => nine::stack(cx, insn, code, code & 1 != 0),
        Some(Pair(transfer)) => pair(cx, insn, transfer),
        Some(Memory(m)) => address(cx, insn, m),
        None => unknown(cx, insn.mnemonic_span, cpu.name(), n),
    }
}

fn pair(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, transfer: bool) -> Option<Vec<Variant>> {
    let parts = operands(insn.operands);
    let [from, to] = parts.as_slice() else {
        cx.error(insn.span, "expected a pair of registers");
        return None;
    };
    let mut post = if transfer { 0x80 } else { 0 };
    for (r, shift) in [(from, 0), (to, 4)] {
        let id = match sole_ident(cx, r).as_deref() {
            Some("a") => 0,
            // Register 1 reads D but only writes its low byte (B).
            Some("d") if transfer && shift == 0 => 1,
            Some("b") => 1,
            Some("x") => 2,
            Some("y") => 3,
            Some("dp") => 4,
            Some("u") => 5,
            Some("s" | "sp") => 6,
            Some("pc") => 7,
            _ => {
                cx.error(span_of(r, insn.span), "invalid Konami-2 transfer register");
                return None;
            }
        };
        post |= id << shift;
    }
    let mut v = opcode(if transfer { 0x3f } else { 0x3e });
    v.bytes.push(post);
    Some(vec![v])
}

fn address(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, m: Modes) -> Option<Vec<Variant>> {
    let span = insn.span;
    let (t, indirect) = index::brackets(cx, insn.operands, span)?;
    let parts = operands(t);
    let [off, base] = parts.as_slice() else {
        if !indirect {
            return memory(cx, t, span, m);
        }
        // [address] defaults to extended indirect. The direct-page form
        // has a distinct postbyte and is available via [<address].
        let direct = size(t).0 == Size::Short;
        let modes = Modes {
            direct: m.direct.filter(|_| direct).map(|code| code | 8),
            extended: m.extended.map(|code| code | 8),
            ..Default::default()
        };
        return memory(cx, t, span, modes);
    };
    let Some(code) = m.indexed else {
        cx.error(span, "instruction has no indexed form");
        return None;
    };
    let Some((reg, step)) = index::register(cx, base) else {
        cx.error(span, "expected an index register");
        return None;
    };
    let rr = match reg.as_str() {
        "x" => 0x20,
        "y" => 0x30,
        "u" => 0x50,
        "s" | "sp" => 0x60,
        "pc" | "pcr" => 0x70,
        _ => {
            cx.error(span, "invalid Konami-2 index register");
            return None;
        }
    };
    let flags = rr | if indirect { 8 } else { 0 };
    let mut v = opcode(code);
    if off.is_empty() {
        let mode = match step {
            1 => 0,
            2 => 1,
            -1 => 2,
            -2 => 3,
            _ => 6,
        };
        v.bytes.push(flags | mode);
        return Some(vec![v]);
    }
    if step != 0 {
        cx.error(span, "auto-update cannot be combined with an offset");
        return None;
    }
    let mode = match sole_ident(cx, off).as_deref() {
        Some("a") => Some(0x80),
        Some("b") => Some(0x81),
        Some("d") => Some(0x87),
        _ => None,
    };
    if let Some(mode) = mode {
        v.bytes.push(flags | mode);
        return Some(vec![v]);
    }
    let (want, t) = size(off);
    let e = expr_of(cx, t, span)?;
    let mut variants = Vec::new();
    for width in [1, 2] {
        if (want == Size::Long && width == 1) || (want == Size::Short && width == 2) {
            continue;
        }
        let mut candidate = v.clone();
        candidate.bytes.push(flags | (3 + width));
        let kind = if rr == 0x70 {
            // PC is sampled after the postbyte, before fetching the offset.
            FixupKind::pcrel(width, 0)
        } else if width == 1 {
            FixupKind::data(1).signed()
        } else {
            FixupKind::data(2)
        };
        field(&mut candidate, e, kind, span);
        variants.push(candidate);
    }
    Some(variants)
}
