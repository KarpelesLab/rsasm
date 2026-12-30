//! Apollo AC68080 scalar additions and AMMX. AMMX is coprocessor 7.
//! The three five-bit register numbers are split between the first word's
//! bits 8, 7, 6 and the EA or extension word. Numbers 0..7 select D0..D7
//! and 8..31 select E0..E23. Scalar register banking instead uses a 7100
//! prefix with a two-bit bank for each operand.

use super::encode::{self, EaCtx, Part, Place, Sz, build};
use super::float::Float;
use super::operand::{self, Mode, Operand, register_text};
use super::{Cpu, M68k, f, table};
use crate::arch::{Architecture, AsmCtx, InsnRequest};
use crate::lexer::{TokKind, Token};
use crate::section::Variant;

// Both late 68k instruction sets and the 6888x math operations. Use the
// 68060 control register set for the common MOVEC controls.
pub(super) static MODEL: table::CpuDef = table::CpuDef {
    name: "68080",
    arch: f::M68040 | f::M68060 | f::M68881,
    ctrl: table::M68060_CTRL,
};

enum Form {
    Read(u16),
    Write(u16),
    Binary(u16),
    Pack(u16),
    Vperm,
}

fn ammx(op: &str) -> Option<Form> {
    use Form::*;
    Some(match op {
        "load" => Read(0x01),
        "loadi" => Read(0x1001),
        "store" => Write(0x04),
        "storei" => Write(0x0104),
        "storem" => Pack(0x05),
        "packuswb" => Pack(0x06),
        "pack3216" => Pack(0x07),
        "pand" => Binary(0x08),
        "por" => Binary(0x09),
        "peor" => Binary(0x0a),
        "pandn" => Binary(0x0b),
        "pavgb" => Binary(0x0c),
        "paddb" => Binary(0x10),
        "paddw" => Binary(0x11),
        "psubb" => Binary(0x12),
        "psubw" => Binary(0x13),
        "paddusb" => Binary(0x14),
        "paddusw" => Binary(0x15),
        "psubusb" => Binary(0x16),
        "psubusw" => Binary(0x17),
        "pmula" => Binary(0x19),
        "pmulh" => Binary(0x1a),
        "pmull" => Binary(0x1b),
        "pcmpeqb" => Binary(0x20),
        "pcmpeqw" => Binary(0x21),
        "pcmphib" => Binary(0x22),
        "pcmphiw" => Binary(0x23),
        "storec" => Pack(0x24),
        "storeilm" => Pack(0x25),
        "storem3" => Pack(0x26),
        "c2p" => Read(0x28),
        "bsel" => Binary(0x29),
        "minterm" => Read(0x2a),
        "pcmpgtb" => Binary(0x2e),
        "pcmpgtw" => Binary(0x2f),
        "pminsb" => Binary(0x30),
        "pminsw" => Binary(0x31),
        "pminub" => Binary(0x32),
        "pminuw" => Binary(0x33),
        "pmaxsb" => Binary(0x34),
        "pmaxsw" => Binary(0x35),
        "pmaxub" => Binary(0x36),
        "pmaxuw" => Binary(0x37),
        "lslq" => Binary(0x38),
        "lsrq" => Binary(0x39),
        "vperm" => Vperm,
        _ => return None,
    })
}

fn number(name: &str, prefix: char) -> Option<u16> {
    let s = name.strip_prefix(prefix)?;
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse().ok()
}

fn vector_reg(cx: &AsmCtx<'_>, piece: &[Token]) -> Option<u16> {
    let text = register_text(cx, piece)?;
    number(&text, 'd')
        .filter(|&n| n < 8)
        .or_else(|| number(&text, 'e').filter(|&n| n < 24).map(|n| n + 8))
}

fn immediate(op: &Operand) -> Option<crate::expr::ExprRef> {
    if let Mode::Imm(expr, _) = op.mode {
        Some(expr)
    } else {
        None
    }
}

fn vector(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    form: Form,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let r = |p| vector_reg(cx, p);
    let (ea, x, y, code, store) = match (form, parts) {
        (Form::Read(code), [src, dst]) => (src, 0, r(dst)?, code, false),
        (Form::Write(code), [src, dst]) => (dst, r(src)?, 0, code, true),
        (Form::Binary(code), [src, a, b]) => (src, r(a)?, r(b)?, code, false),
        (Form::Pack(code), [a, b, dst]) => (dst, r(a)?, r(b)?, code, true),
        (Form::Vperm, [imm, a, b, c]) if matches!(size, "" | "l") => {
            let (a, b, c) = (r(a)?, r(b)?, r(c)?);
            let op = operand::single(cx, imm)?;
            let (bytes, fixups) = encode::immediate(cx, immediate(&op)?, Sz::L, op.span)?;
            let first = 0xfe3f | ((a >> 4) << 8) | ((b >> 4) << 7) | ((c >> 4) << 6);
            let second = ((b & 15) << 12) | ((c & 15) << 8) | (a & 15);
            return Some(build(
                first,
                vec![
                    Part::fixed(second.to_be_bytes().to_vec()),
                    Part::words(bytes, fixups),
                ],
            ));
        }
        _ => return None,
    };
    let mut first = 0xfe00 | ((x >> 4) << 7) | ((y >> 4) << 6);
    let second = ((x & 15) << 12) | ((y & 15) << 8) | code;
    let mut words = vec![Part::fixed(second.to_be_bytes().to_vec())];
    if let Some(n) = vector_reg(cx, ea) {
        if !matches!(size, "" | "q") {
            return None;
        }
        first |= ((n >> 4) << 8) | (n & 15);
    } else {
        if register_text(cx, ea)
            .is_some_and(|s| number(&s, 'e').is_some() || number(&s, 'd').is_some())
        {
            return None;
        }
        let (op, b_base) = operand::apollo(cx, ea)?;
        if b_base {
            first |= 0x100;
        }
        let modes = if store { encode::MEM_ALT } else { encode::DATA };
        if encode::class(&op) & modes == 0 || !op.brace.is_empty() {
            return None;
        }
        let float = match size {
            "" | "q" => Some(Float::Double),
            "w" if immediate(&op).is_some() => {
                first |= 0x100;
                None
            }
            _ => return None,
        };
        words.push(Part::low(encode::ea(
            cx,
            &op,
            EaCtx {
                cpu,
                size: Sz::W,
                float,
            },
        )?));
    }
    Some(build(first, words))
}

fn general(op: &Operand) -> Option<u16> {
    match op.mode {
        Mode::DReg(n) => Some(n.into()),
        Mode::AReg(n) => Some(8 + u16::from(n)),
        _ => None,
    }
}

// AC68080 PRM p. 37. Some counters only exist on earlier cores. Keep
// Apollo-only names local so they can still be labels on other CPUs.
fn control(cx: &AsmCtx<'_>, p: &[Token]) -> Option<u16> {
    Some(match register_text(cx, p)?.as_str() {
        "ccc" => 0x809,
        "iep1" => 0x80a,
        "iep2" => 0x80b,
        "bpc" => 0x80c,
        "bpw" => 0x80d,
        "dch" => 0x80e,
        "dcm" => 0x80f,
        "acc0" => 0x81c,
        "acc1" => 0x81d,
        "str" => 0x00a,
        "stc" => 0x00b,
        "iep3" | "sth" => 0x00c,
        "stb" => 0x00d,
        "mwr" => 0x00e,
        _ => return None,
    })
}

fn movec(cx: &mut AsmCtx<'_>, size: &str, src: &[Token], dst: &[Token]) -> Option<Vec<Variant>> {
    if !matches!(size, "" | "l") {
        return None;
    }
    let (code, ctl, reg) = if let Some(c) = control(cx, src) {
        (0x4e7a, c, dst)
    } else {
        (0x4e7b, control(cx, dst)?, src)
    };
    let reg = operand::single(cx, reg)?;
    if !reg.brace.is_empty() {
        return None;
    }
    let ext = general(&reg)? << 12 | ctl;
    Some(build(code, vec![Part::fixed(ext.to_be_bytes().to_vec())]))
}

// The mode field of TOUCH is fixed at 6. Page 48 mentions a full
// extension, but the encoding specifies a brief word with no multiplier.
fn touch(cx: &mut AsmCtx<'_>, cpu: Cpu, t: &[Token]) -> Option<Vec<Variant>> {
    let addr = operand::single(cx, t)?;
    let Mode::Indexed {
        base: operand::Base::A(_),
        index: Some(index),
        ..
    } = addr.mode
    else {
        return None;
    };
    if index.suppressed || index.scale != 1 || !addr.brace.is_empty() {
        return None;
    }
    let mut alts = encode::ea(
        cx,
        &addr,
        EaCtx {
            cpu,
            size: Sz::L,
            float: None,
        },
    )?;
    alts.retain(|a| a.field >> 3 == 6 && a.bytes.len() == 2 && a.bytes[0] & 1 == 0);
    if alts.is_empty() {
        return None;
    }
    Some(build(0xf600, vec![Part::low(alts)]))
}

fn scalar(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    req: &InsnRequest<'_>,
) -> Option<Vec<Variant>> {
    let ops = operand::parse_list(cx, &req.cursor())?;
    if ops.iter().any(|x| !x.brace.is_empty()) {
        return None;
    }
    let long = matches!(size, "" | "l");
    let ecx = EaCtx {
        cpu,
        size: Sz::L,
        float: None,
    };
    match (op, ops.as_slice()) {
        ("extub" | "extuw", [dst]) if long => {
            let Mode::DReg(d) = dst.mode else { return None };
            let base = if op == "extub" { 0x4bc0 } else { 0x4dc0 };
            Some(build(base | u16::from(d), vec![]))
        }
        ("perm", [imm, src, dst]) if matches!(size, "" | "b" | "w" | "l") => {
            let v = cx.constant(immediate(imm)?)?;
            if !(0..=4095).contains(&v) {
                return None;
            }
            let ext = (general(dst)? << 12) | v as u16;
            Some(build(
                0x4cc0 | general(src)?,
                vec![Part::fixed(ext.to_be_bytes().to_vec())],
            ))
        }
        ("mov3q", [imm, dst]) if long && encode::class(dst) & encode::ALTERABLE != 0 => {
            let value = match cx.constant(immediate(imm)?)? {
                -1 => 0,
                v @ 1..=7 => v as u16,
                _ => return None,
            };
            Some(build(
                0xa040 | (value << 9),
                vec![Part::low(encode::ea(cx, dst, ecx)?)],
            ))
        }
        ("addiw" | "cmpiw" | "moviw", [imm, dst])
            if long && encode::class(dst) & encode::ALTERABLE != 0 =>
        {
            let (bytes, fixups) = encode::immediate(cx, immediate(imm)?, Sz::W, imm.span)?;
            let (base, place) = match op {
                "addiw" => (0x06c0, Place::Low),
                "cmpiw" => (0x4e00, Place::Low),
                _ => (0x303d, Place::MoveDst),
            };
            let ea = Part {
                alts: encode::ea(cx, dst, ecx)?,
                place,
            };
            Some(build(base, vec![Part::words(bytes, fixups), ea]))
        }
        ("abs" | "min" | "max" | "movex", [src, dst]) => {
            let sz = match size {
                "" | "w" => Sz::W,
                "l" => Sz::L,
                "b" if op != "movex" => Sz::B,
                _ => return None,
            };
            let (ea, reg) = if let Some(reg) = general(dst) {
                (src, reg << 12)
            } else if encode::class(dst) & encode::MEM_ALT != 0 {
                (dst, 0x800 | (general(src)? << 12))
            } else {
                return None;
            };
            let ext = reg
                | match op {
                    "abs" => 1,
                    "min" => 2,
                    "max" => 3,
                    _ => 16,
                };
            let alts = encode::ea(cx, ea, EaCtx { size: sz, ..ecx })?;
            Some(build(
                0x0e00 | (sz.bits() << 6),
                vec![Part::fixed(ext.to_be_bytes().to_vec()), Part::low(alts)],
            ))
        }
        _ => None,
    }
}

// LEA (Bn),An is a dedicated transfer with mode 1, unlike the usual
// address indirect mode 2. No displacement or index is allowed.
fn b_indirect(cx: &AsmCtx<'_>, p: &[Token]) -> Option<u16> {
    use crate::lexer::Punct;
    let reg = match p {
        [left, inside @ .., right]
            if left.is_punct(Punct::LParen) && right.is_punct(Punct::RParen) =>
        {
            inside
        }
        [inside @ .., at] if at.is_punct(Punct::At) && cx.dialect == crate::lexer::Dialect::Gas => {
            inside
        }
        _ => return None,
    };
    number(&register_text(cx, reg)?, 'b').filter(|&n| n < 8)
}

// A B register as the source or destination of MOVE.L reuses the byte
// MOVE's otherwise unavailable address-register form.
fn breg(
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    op: &str,
    size: &str,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let extended = matches!(op, "abs" | "min" | "max" | "movex");
    if !extended && size != "l" && !(size.is_empty() && op == "lea") {
        return None;
    }
    let [src, dst] = parts else {
        return None;
    };
    let b = |p| number(&register_text(cx, p)?, 'b').filter(|&n| n < 8);
    let (bs, bd) = (b(src), b(dst));
    if extended || matches!(op, "add" | "sub" | "cmp" | "and" | "or" | "eor") {
        let size = match size {
            "l" => Sz::L,
            "w" | "" => Sz::W,
            "b" if op != "movex" => Sz::B,
            _ => return None,
        };
        let code = match op {
            "abs" => 1,
            "min" => 2,
            "max" => 3,
            "or" => 4,
            "eor" => 5,
            "and" => 6,
            "add" => 8,
            "sub" => 9,
            "cmp" => 10,
            _ => 16,
        };
        let ecx = EaCtx {
            cpu,
            size,
            float: None,
        };
        let (ext, alts) = if let Some(dst) = bd {
            let mut ext = 0x8080 | (dst << 12) | code;
            let ea = if let Some(src) = bs {
                ext |= 0x100;
                vec![encode::Alt::field(1, src as u8)]
            } else {
                let operand = operand::single(cx, src)?;
                encode::ea(cx, &operand, ecx)?
            };
            (ext, ea)
        } else {
            let src = bs?;
            let ea = operand::single(cx, dst)?;
            if let Some(reg) = general(&ea) {
                // ADD/SUB/CMP from Bn to Dn have a short form.
                if reg < 8 && matches!(op, "add" | "sub" | "cmp") {
                    let base = match op {
                        "add" => 0x71f0,
                        "sub" => 0x71d0,
                        _ => 0xc180,
                    };
                    return Some(build(base | (reg << 9) | src, vec![]));
                }
                (
                    0x0100 | (reg << 12) | code,
                    vec![encode::Alt::field(1, src as u8)],
                )
            } else if extended && encode::class(&ea) & encode::MEM_ALT != 0 {
                (0x8880 | (src << 12) | code, encode::ea(cx, &ea, ecx)?)
            } else {
                return None;
            }
        };
        return Some(build(
            0x0e00 | (size.bits() << 6),
            vec![Part::fixed(ext.to_be_bytes().to_vec()), Part::low(alts)],
        ));
    }
    let (other, n, source) = match (bs, bd) {
        (Some(n), None) => (dst, n, true),
        (None, Some(n)) => (src, n, false),
        _ => return None,
    };
    let (ea, bank) = operand::apollo(cx, other)?;
    if bank || !ea.brace.is_empty() {
        return None;
    }
    let ecx = EaCtx {
        cpu,
        size: Sz::L,
        float: None,
    };
    let class = encode::class(&ea);
    let (base, place) = match op {
        "move" if source && class & encode::DATA_ALT != 0 => (0x1008 | n, Place::MoveDst),
        "move" | "movea" if !source && class & encode::DATA != 0 => (0x1040 | (n << 9), Place::Low),
        "lea" if !source && class & encode::CONTROL != 0 => (0x4140 | (n << 9), Place::Low),
        "addq" | "subq" if !source => {
            let imm = cx.constant(immediate(&ea)?)?;
            if !(1..=8).contains(&imm) {
                return None;
            }
            return Some(build(
                0x5008 | ((imm as u16 & 7) << 9) | (u16::from(op == "subq") << 8) | n,
                vec![],
            ));
        }
        _ => return None,
    };
    Some(build(
        base,
        vec![Part {
            alts: encode::ea(cx, &ea, ecx)?,
            place,
        }],
    ))
}

// The prefix carries two register banks and the XOR of the second FP
// operand and the independent result. Splitting that XOR across the bank
// and low register fields preserves the normal 68881 two-operand opcode.
fn fp_number(cx: &AsmCtx<'_>, p: &[Token]) -> Option<u16> {
    let name = register_text(cx, p)?;
    if let Some(s) = name.strip_prefix("fp") {
        return s.parse().ok().filter(|&n| n < 8 && s.len() == 1);
    }
    number(&name, 'e').filter(|&n| n < 24).map(|n| n + 8)
}

fn three_operand(op: &str) -> bool {
    matches!(
        op,
        "fadd"
            | "fsub"
            | "fmul"
            | "fdiv"
            | "fsadd"
            | "fssub"
            | "fsmul"
            | "fsdiv"
            | "fdadd"
            | "fdsub"
            | "fdmul"
            | "fddiv"
            | "fsglmul"
            | "fsgldiv"
    )
}

fn floating(
    arch: &M68k,
    cx: &mut AsmCtx<'_>,
    op: &str,
    size: &str,
    req: &InsnRequest<'_>,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let mut prefix = 0x7100;
    let (pieces, len) = match parts {
        [_, second, dst] if three_operand(op) => {
            let delta = fp_number(cx, second)? ^ fp_number(cx, dst)?;
            prefix |= ((delta & 7) << 9) | ((delta >> 3) << 4);
            (&parts[..2], req.operands.len().checked_sub(dst.len() + 1)?)
        }
        [_] | [_, _] => (parts, req.operands.len()),
        _ => return None,
    };
    let mut tokens = req.operands[..len].to_vec();
    let mov = matches!(op, "fmove" | "fsmove" | "fdmove");
    let fp_format = matches!(size, "" | "x");
    let fp_src = fp_number(cx, pieces[0]);
    let fp_dst = pieces.get(1).and_then(|p| fp_number(cx, p));
    if mov && !fp_format && fp_src.is_some_and(|n| n >= 8) && fp_dst.is_some_and(|n| n >= 8) {
        return None;
    }
    for (i, p) in pieces.iter().enumerate() {
        let Some(name) = register_text(cx, p) else {
            continue;
        };
        let Some(n) = number(&name, 'e') else {
            continue;
        };
        if n >= 24 {
            return None;
        }
        let bank = 1 + (n >> 3);
        if i == 0 {
            prefix |= bank << 2;
            if pieces.len() == 1 && op != "ftst" {
                prefix |= bank;
            }
        } else {
            prefix |= bank;
        }
        // With a non-extended format, E can instead select the banked
        // data register in the effective address of an FP operation.
        let as_fp = fp_format
            || if i == 0 {
                mov && fp_dst.is_none()
            } else {
                !mov || fp_src.is_none()
            };
        let reg = if as_fp { "fp" } else { "d" };
        let original = p.last()?;
        let pos = req
            .operands
            .iter()
            .position(|t| std::ptr::eq(t, original))?;
        tokens[pos].kind = TokKind::Ident(cx.interner.intern(&format!("{reg}{}", n & 7)));
    }
    let mnemonic = if size.is_empty() {
        let ext = if fp_src.is_some() { "x" } else { "w" };
        cx.interner.intern(&format!("{op}.{ext}"))
    } else {
        req.mnemonic
    };
    let mut out = arch.assemble(
        cx,
        &InsnRequest {
            mnemonic,
            operands: &tokens,
            ..*req
        },
    )?;
    for v in &mut out {
        add_prefix(v, prefix);
    }
    Some(out)
}

fn add_prefix(v: &mut Variant, prefix: u16) {
    v.bytes.splice(..0, prefix.to_be_bytes());
    for fix in &mut v.fixups {
        fix.offset += 2;
    }
}

fn banked(
    arch: &M68k,
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    parts: &[&[Token]],
) -> Option<Vec<Variant>> {
    let mut tokens = req.operands.to_vec();
    let mut prefix = 0x7100u16;
    for (i, p) in parts.iter().enumerate() {
        if let Some(name) = register_text(cx, p)
            && let Some(reg) = number(&name, 'e')
        {
            if reg >= 24 {
                return None;
            }
            let bank = 1 + (reg >> 3);
            prefix |= bank << if i == 0 || i + 1 < parts.len() { 2 } else { 0 };
            let original = p.last()?;
            let i = req
                .operands
                .iter()
                .position(|t| std::ptr::eq(t, original))?;
            tokens[i].kind = TokKind::Ident(cx.interner.intern(&format!("d{}", reg & 7)));
        }
    }
    if prefix == 0x7100 {
        return None;
    }
    let mut out = arch.assemble(
        cx,
        &InsnRequest {
            operands: &tokens,
            ..*req
        },
    )?;
    for v in &mut out {
        // When the MOVEX source is banked it occupies the extension
        // register. Write the other register through the EA field.
        if cx
            .name(req.mnemonic)
            .to_ascii_lowercase()
            .starts_with("movex")
            && prefix & 12 != 0
            && v.bytes.len() == 4
            && v.bytes[1] & 0x3f < 16
            && v.bytes[2] & 0x08 == 0
        {
            let src = v.bytes[1] & 15;
            v.bytes[1] = (v.bytes[1] & 0xf0) | (v.bytes[2] >> 4);
            v.bytes[2] = (src << 4) | 8;
        }
        add_prefix(v, prefix);
    }
    Some(out)
}

pub(super) fn assemble(
    arch: &M68k,
    cx: &mut AsmCtx<'_>,
    cpu: Cpu,
    name: &str,
    req: &InsnRequest<'_>,
) -> Option<Option<Vec<Variant>>> {
    let (op, size) = name.split_once('.').unwrap_or((name, ""));
    let parts = req.cursor().split_commas();
    let before = cx.diags.error_count();
    // The Apollo data registers are wide enough for FMOVE.D from FP.
    // The ordinary 68881 encoder requires memory for this direction.
    let result = if (op, size) == ("fmove", "d")
        && let [src, dst] = parts.as_slice()
        && let Some(a) = fp_number(cx, src)
        && let Some(b) = vector_reg(cx, dst)
        && (a < 8 || b < 8)
    {
        let mut v = Variant::new(Vec::new());
        if a >= 8 || b >= 8 {
            v.bytes
                .extend((0x7100 | (a >> 3) << 2 | (b >> 3)).to_be_bytes());
        }
        v.bytes.extend((0xf200 | (b & 7)).to_be_bytes());
        v.bytes.extend((0x7400 | ((a & 7) << 7)).to_be_bytes());
        Some(vec![v])
    } else if matches!(op, "movec" | "movecl" | "movc")
        && let [src, dst] = parts.as_slice()
        && (control(cx, src).is_some() || control(cx, dst).is_some())
    {
        movec(cx, size, src, dst)
    } else if op == "lea"
        && let [src, dst] = parts.as_slice()
        && let Some(b) = b_indirect(cx, src)
    {
        let reg = register_text(cx, dst)
            .and_then(|s| super::reg::lookup(&s, cx.dialect == crate::lexer::Dialect::Gas));
        match (reg, size) {
            (Some(super::reg::Reg::A(n)), "" | "l") => {
                Some(build(0x41c8 | u16::from(n) << 9 | b, vec![]))
            }
            _ => None,
        }
    } else if op == "touch" {
        match (size, parts.as_slice()) {
            ("", [addr]) => touch(cx, cpu, addr),
            _ => None,
        }
    } else if let Some(form) = ammx(op) {
        vector(cx, cpu, form, size, &parts)
    } else {
        let has_reg = |prefix| {
            parts
                .iter()
                .any(|p| register_text(cx, p).is_some_and(|s| number(&s, prefix).is_some()))
        };
        let scalar_op = matches!(
            op,
            "extub"
                | "extuw"
                | "addiw"
                | "cmpiw"
                | "moviw"
                | "mov3q"
                | "perm"
                | "abs"
                | "min"
                | "max"
                | "movex"
        );
        let ordinary = matches!(
            op,
            "move"
                | "movea"
                | "moveq"
                | "add"
                | "sub"
                | "cmp"
                | "addq"
                | "subq"
                | "and"
                | "eor"
                | "or"
                | "not"
                | "neg"
                | "clr"
                | "tst"
                | "asr"
                | "asl"
                | "lsl"
                | "lsr"
                | "ror"
                | "rol"
                | "lea"
        );
        let fp_op = three_operand(op)
            || matches!(
                op,
                "fmove"
                    | "fsmove"
                    | "fdmove"
                    | "fabs"
                    | "fsabs"
                    | "fdabs"
                    | "fneg"
                    | "fsneg"
                    | "fdneg"
                    | "fint"
                    | "fintrz"
                    | "fsqrt"
                    | "fssqrt"
                    | "fdsqrt"
                    | "fcmp"
                    | "ftst"
            );
        if fp_op && (parts.len() == 3 || has_reg('e')) {
            floating(arch, cx, op, size, req, &parts)
        } else if (scalar_op || ordinary) && has_reg('e') {
            banked(arch, cx, req, &parts)
        } else if (ordinary || scalar_op) && has_reg('b') {
            breg(cx, cpu, op, size, &parts)
        } else if scalar_op {
            scalar(cx, cpu, op, size, req)
        } else {
            return None;
        }
    };
    if result.is_none() && before == cx.diags.error_count() {
        cx.error(
            req.span,
            format!("invalid 68080 operands or size for `{name}`"),
        );
    }
    Some(result)
}
