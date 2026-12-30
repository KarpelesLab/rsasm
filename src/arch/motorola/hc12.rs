//! Original M68HC12 instruction set. See CPU12RG tables 1 through 6
//! and the CPU12 Reference Manual, section 3.11 on multi-operand addressing.
use super::hc12_index::Index;
use super::*;
use crate::lexer::Token;
use crate::section::FixupKind;
use crate::source::Span;

#[rustfmt::skip]
fn simple(n: &str) -> Option<u16> {
    Some(match n {
        "bgnd" => 0, "mem" => 1, "iny" => 2, "dey" => 3,
        "inx" => 8, "dex" => 9, "rtc" => 10, "rti" => 11,
        "ediv" => 0x11, "mul" => 0x12, "emul" => 0x13,
        "pulx" => 0x30, "puly" => 0x31, "pula" => 0x32, "pulb" => 0x33,
        "pshx" => 0x34, "pshy" => 0x35, "psha" => 0x36, "pshb" => 0x37,
        "pulc" => 0x38, "pshc" => 0x39, "puld" => 0x3a, "pshd" => 0x3b,
        "wavr" => 0x3c, "rts" => 0x3d, "wai" => 0x3e, "swi" => 0x3f,
        "lsrd" => 0x49, "asld" | "lsld" => 0x59,
        "clra" => 0x87, "clrb" => 0xc7, "tsta" => 0x97, "tstb" => 0xd7, "nop" => 0xa7,
        "aba" => 0x1806, "daa" => 0x1807, "tab" => 0x180e, "tba" => 0x180f,
        "idiv" => 0x1810, "fdiv" => 0x1811, "emuls" => 0x1813,
        "edivs" => 0x1814, "idivs" => 0x1815, "sba" => 0x1816, "cba" => 0x1817,
        "rev" => 0x183a, "revw" => 0x183b, "wav" => 0x183c, "stop" => 0x183e,
        // Compatibility mnemonics specified by the CPU12 instruction summary.
        "abx" => 0x1ae5, "aby" => 0x19ed, "des" => 0x1b9f, "ins" => 0x1b81,
        "clc" => 0x10fe, "clv" => 0x10fd, "cli" => 0x10ef,
        "sec" => 0x1401, "sev" => 0x1402, "sei" => 0x1410,
        "tap" => 0xb702, "tpa" => 0xb720, "tsx" => 0xb775, "tsy" => 0xb776,
        "txs" => 0xb757, "tys" => 0xb767, "xgdx" => 0xb7c5, "xgdy" => 0xb7c6,
        _ => {
            let (stem, high) = if let Some(stem) = n.strip_suffix('a') { (stem,0x40) }
                else { (n.strip_suffix('b')?,0x50) };
            high | unary_slot(stem)?
        }
    })
}

fn unary_slot(n: &str) -> Option<u16> {
    Some(match n {
        "neg" => 0,
        "com" => 1,
        "inc" => 2,
        "dec" => 3,
        "lsr" => 4,
        "rol" => 5,
        "ror" => 6,
        "asr" => 7,
        "asl" | "lsl" => 8,
        _ => return None,
    })
}

fn modes(n: &str) -> Option<Modes> {
    let memory_only = match n {
        "jmp" => Some((0x05, 0x06)),
        "tst" => Some((0xe7, 0xf7)),
        "clr" => Some((0x69, 0x79)),
        _ => unary_slot(n).map(|slot| (0x60 | slot, 0x70 | slot)),
    };
    if let Some((idx, ext)) = memory_only {
        return Some(Modes {
            indexed: Some(idx),
            extended: Some(ext),
            ..Default::default()
        });
    }
    if let Some(base) = alu(n)
        && base & 15 != 7
    {
        return Some(Modes::row(base, 1));
    }
    let indexed = |op| {
        Some(Modes {
            indexed: Some(op),
            ..Default::default()
        })
    };
    let word = |op| Some(Modes::row(op, 2));
    // Store rows start at $5A for direct, $6A for indexed and $7A for extended.
    let store = |op| Some(Modes::row(op, 0));
    match n {
        "sta" | "staa" => store(0x4a),
        "stb" | "stab" => store(0x4b),
        "std" => store(0x4c),
        "sty" => store(0x4d),
        "stx" => store(0x4e),
        "sts" => store(0x4f),
        "subd" => word(0x83),
        "cpd" | "cmpd" => word(0x8c),
        "cpy" | "cmpy" => word(0x8d),
        "cpx" | "cmpx" => word(0x8e),
        "cps" | "cmps" => word(0x8f),
        "addd" => word(0xc3),
        "ldd" => word(0xcc),
        "ldy" => word(0xcd),
        "ldx" => word(0xce),
        "lds" => word(0xcf),
        "jsr" => Some(Modes {
            imm: None,
            direct: Some(0x17),
            indexed: Some(0x15),
            extended: Some(0x16),
        }),
        "andcc" | "orcc" => Some(Modes {
            imm: Some((if n == "andcc" { 0x10 } else { 0x14 }, 1)),
            ..Default::default()
        }),
        "emacs" => Some(Modes {
            extended: Some(0x1812),
            ..Default::default()
        }),
        "leay" => indexed(0x19),
        "leax" => indexed(0x1a),
        "leas" => indexed(0x1b),
        "maxa" => indexed(0x1818),
        "mina" => indexed(0x1819),
        "emaxd" => indexed(0x181a),
        "emind" => indexed(0x181b),
        "maxm" => indexed(0x181c),
        "minm" => indexed(0x181d),
        "emaxm" => indexed(0x181e),
        "eminm" => indexed(0x181f),
        "tbl" => indexed(0x183d),
        "etbl" => indexed(0x183f),
        _ => None,
    }
}

const LOOP_OPS: [&str; 6] = ["dbeq", "dbne", "tbeq", "tbne", "ibeq", "ibne"];
const BIT_OPS: [&str; 4] = ["bset", "bclr", "brset", "brclr"];

pub(super) fn is_mnemonic(n: &str) -> bool {
    simple(n).is_some()
        || modes(n).is_some()
        || LOOP_OPS.contains(&n)
        || BIT_OPS.contains(&n)
        || branch(n).is_some()
        || n.strip_prefix('l').and_then(branch).is_some()
        || matches!(
            n,
            "bsr" | "tfr" | "exg" | "sex" | "movb" | "movw" | "call" | "trap"
        )
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    n: &str,
) -> Option<Vec<Variant>> {
    if let Some(code) = simple(n) {
        return implied(cx, insn, code);
    }
    if let Some(code) = branch(n).or((n == "bsr").then_some(7)) {
        return jump(cx, insn, code, 1);
    }
    if let Some(code) = n.strip_prefix('l').and_then(branch) {
        return jump(cx, insn, 0x1800 | code, 2);
    }
    if let Some(i) = LOOP_OPS.iter().position(|&s| s == n) {
        return loop_branch(cx, insn, (i as u8) << 5);
    }
    if let Some(i) = BIT_OPS.iter().position(|&s| s == n) {
        return bit(cx, insn, 0x0c + i as u16);
    }
    if let Some(m) = modes(n) {
        let span = insn.span;
        let (inner, indirect) = index::brackets(cx, insn.operands, span)?;
        let parts = operands(inner);
        let [offset, base] = parts.as_slice() else {
            if indirect {
                cx.error(span, "expected [offset,register] or [D,register]");
                return None;
            }
            return memory(cx, inner, span, m);
        };
        let Some(code) = m.indexed else {
            cx.error(span, "instruction has no indexed mode");
            return None;
        };
        if indirect && matches!(n, "leax" | "leay" | "leas" | "tbl" | "etbl") {
            cx.error(span, "instruction does not allow indirection");
            return None;
        }
        let mut index = Index::new(offset, base);
        index.indirect = indirect;
        index.single = matches!(n, "tbl" | "etbl");
        return index.encode(cx, opcode(code), span);
    }
    match n {
        "exg" | "tfr" | "sex" => pair(cx, insn, n),
        "movb" | "movw" => mov(cx, insn, if n == "movb" { 1 } else { 2 }),
        "call" => call(cx, insn),
        "trap" => {
            let e = expr_of(cx, hash(insn.operands).unwrap_or(insn.operands), insn.span)?;
            let Some(number @ (0x30..=0x39 | 0x40..=0xff)) = cx.constant(e) else {
                cx.error(
                    insn.span,
                    "TRAP requires a constant in $30..$39 or $40..$FF",
                );
                return None;
            };
            Some(vec![opcode(0x1800 | number as u16)])
        }
        _ => unknown(cx, insn.mnemonic_span, Hc12.name(), n),
    }
}

fn register(cx: &mut AsmCtx<'_>, t: &[Token], span: Span) -> Option<u8> {
    Some(match sole_ident(cx, t).as_deref() {
        Some("a") => 0,
        Some("b") => 1,
        Some("ccr" | "cc" | "c") => 2,
        Some("d") => 4,
        Some("x") => 5,
        Some("y") => 6,
        Some("sp" | "s") => 7,
        _ => {
            cx.error(span_of(t, span), "invalid CPU12 register");
            return None;
        }
    })
}

fn pair(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, n: &str) -> Option<Vec<Variant>> {
    let parts = operands(insn.operands);
    let [src, dst] = parts.as_slice() else {
        return bad_operands(cx, insn.span, n);
    };
    let a = register(cx, src, insn.span)?;
    let b = register(cx, dst, insn.span)?;
    if n == "sex" && (a > 2 || b < 4) {
        cx.error(insn.span, "SEX requires a byte source and word destination");
        return None;
    }
    let mut v = opcode(0xb7);
    let exchange_bit = if n == "exg" { 0x80 } else { 0 };
    v.bytes.push(exchange_bit | (a << 4) | b);
    Some(vec![v])
}

fn loop_branch(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, code: u8) -> Option<Vec<Variant>> {
    let parts = operands(insn.operands);
    let [r, target] = parts.as_slice() else {
        cx.error(insn.span, "expected a counter register and branch target");
        return None;
    };
    let counter = register(cx, r, insn.span)?;
    if counter == 2 {
        cx.error(insn.span, "CCR cannot be a loop counter");
        return None;
    }
    let mut v = opcode(4);
    // Bit 8 of the signed relative offset occupies bit 4 of the postbyte.
    let k = FixupKind::pcrel(2, 2)
        .with_field(9, 1)
        .scatter(|word, n| word | (n as u64 & 0xff) | ((n as u64 & 0x100) << 4));
    field(&mut v, expr_of(cx, target, insn.span)?, k, insn.span);
    v.bytes[1] = code | counter;
    Some(vec![v])
}

fn bit(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, code: u16) -> Option<Vec<Variant>> {
    let span = insn.span;
    let mut parts = operands(insn.operands);
    let branch = code >= 0x0e;
    if parts.len() < 2 + usize::from(branch) {
        cx.error(span, "expected address, mask and optional branch target");
        return None;
    }
    let target = if branch {
        Some(expr_of(cx, parts.pop()?, span)?)
    } else {
        None
    };
    let mask = parts.pop()?;
    let mask = expr_of(cx, hash(mask).unwrap_or(mask), span)?;
    let mut variants = match parts.as_slice() {
        [t] => memory(
            cx,
            t,
            span,
            Modes {
                direct: Some(code | 0x40),
                extended: Some(code | 0x10),
                ..Default::default()
            },
        )?,
        [offset, base] => {
            let mut index = Index::new(offset, base);
            index.tail = if branch { 2 } else { 1 };
            index.encode(cx, opcode(code), span)?
        }
        _ => {
            cx.error(span, "expected one memory address");
            return None;
        }
    };
    for v in &mut variants {
        data(v, mask, 1, span);
        if let Some(target) = target {
            relative(v, target, 1, span);
        }
    }
    Some(variants)
}

fn call(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>> {
    let span = insn.span;
    let (inner, indirect) = index::brackets(cx, insn.operands, span)?;
    let mut parts = operands(inner);
    if indirect {
        let [offset, base] = parts.as_slice() else {
            return bad_operands(cx, span, "call");
        };
        let mut index = Index::new(offset, base);
        index.indirect = true;
        // The page comes from the third byte at the indirect address.
        return index.encode(cx, opcode(0x4b), span);
    }
    let Some(page) = parts.pop() else {
        return bad_operands(cx, span, "call");
    };
    let page = expr_of(cx, hash(page).unwrap_or(page), span)?;
    let mut variants = match parts.as_slice() {
        [t] => memory(
            cx,
            t,
            span,
            Modes {
                extended: Some(0x4a),
                ..Default::default()
            },
        )?,
        [offset, base] => {
            let mut index = Index::new(offset, base);
            index.tail = 1;
            index.encode(cx, opcode(0x4b), span)?
        }
        _ => return bad_operands(cx, span, "call"),
    };
    for v in &mut variants {
        field(v, page, FixupKind::data(1).with_limits(0, 255), span);
    }
    Some(variants)
}

/// A MOV stores indexed postbytes before any immediate or extended bytes.
/// An indexed source always comes first when both operands are indexed.
fn mov(cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>, width: u8) -> Option<Vec<Variant>> {
    let span = insn.span;
    let parts = operands(insn.operands);
    let (src, dst) = match parts.as_slice() {
        [_, _] => parts.split_at(1),
        [_, second, _] if hc12_index::is_base(cx, second) => parts.split_at(2),
        [_, _, _] => parts.split_at(1),
        [_, _, _, _] => parts.split_at(2),
        _ => {
            cx.error(span, "expected source and destination for MOV");
            return None;
        }
    };
    let imm = hash(src[0]);
    let src_idx = src.len() == 2;
    let dst_idx = dst.len() == 2;
    if hash(dst[0]).is_some() || src_idx && imm.is_some() {
        cx.error(span, "only the MOV source may be immediate");
        return None;
    }
    let base = if width == 1 { 0x1808 } else { 0x1800 };
    let row = if src_idx {
        2
    } else if imm.is_some() {
        0
    } else {
        1
    };
    let mut v = opcode(base + row + if dst_idx { 0 } else { 3 });

    // CPU12 Reference Manual table 3-3. For an indexed source the queue
    // bias cancels the remaining bytes. For an indexed destination it
    // adds to them, even after fetching the first of two postbytes.
    if let [off, base] = src {
        let mut index = Index::new(off, base);
        index.single = true;
        v = index.encode(cx, v, span)?.pop()?;
    }
    if let [off, base] = dst {
        let mut index = Index::new(off, base);
        index.single = true;
        index.tail = if src_idx {
            1
        } else if imm.is_some() {
            2 * width as i8
        } else {
            4
        };
        v = index.encode(cx, v, span)?.pop()?;
    }
    if let Some(t) = imm {
        data(&mut v, immediate(cx, t, span)?, width, span);
    }
    for operand in [src, dst] {
        if let [t] = operand
            && hash(t).is_none()
        {
            let (want, t) = size(t);
            if want == Size::Short {
                cx.error(span, "MOV has no direct-page mode");
                return None;
            }
            data(&mut v, expr_of(cx, t, span)?, 2, span);
        }
    }
    Some(vec![v])
}
