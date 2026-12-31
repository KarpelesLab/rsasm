//! Apollo AC68080 scalar additions and AMMX. AMMX is coprocessor 7.
//! The three five-bit register numbers are split between the first word's
//! bits 8, 7, 6 and the EA or extension word. Numbers 0..7 select D0..D7
//! and 8..31 select E0..E23. Scalar register banking instead uses a 7100
//! prefix with a two-bit bank for each operand.

use super::encode::{self, EaCtx, Part, Place, Sz, build};
mod ammx;
mod extended;
mod fpu;
mod fusion;
mod texture;
use super::operand::{self, Mode, Operand, register_text};
use super::{Cpu, M68k, branch, f, insn, table};
use crate::arch::{Architecture, AsmCtx, InsnRequest};
use crate::lexer::{Punct, TokKind, Token};
use crate::section::Variant;

// Prefer the core 12898 MOVE and MOVEX register fields over BANK.
pub(super) const NEA: u32 = 1 << 30;
// PRM p. 92 warns of a Line-F exception on current cores. Keep these
// experimental ID-6 opcodes separate from the ordinary 6888x FPU.
pub(super) const APOLLO_FPU: u32 = 1 << 29;

// Both late 68k instruction sets and the 6888x math operations. Use the
// 68060 control register set for the common MOVEC controls.
pub(super) static MODEL: table::CpuDef = table::CpuDef {
    name: "68080",
    arch: f::M68040 | f::M68060 | f::M68881,
    ctrl: table::M68060_CTRL,
};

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

// AMMX (ID 7) and ApolloFPU (ID 6) split both register numbers between
// high bits in the opcode and the top nibbles of the extension word.
fn vector_words(id: u16, x: u16, y: u16, code: u16) -> (u16, u16) {
    (
        0xf000 | id << 9 | ((x >> 4) << 7) | ((y >> 4) << 6),
        ((x & 15) << 12) | ((y & 15) << 8) | code,
    )
}

fn immediate(op: &Operand) -> Option<crate::expr::ExprRef> {
    if let Mode::Imm(expr, _) = op.mode {
        Some(expr)
    } else {
        None
    }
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
    Some(match register_text(cx, p)?.as_ref() {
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
            if long
                && encode::class(dst) & encode::ALTERABLE != 0
                && !(op == "moviw" && matches!(dst.mode, Mode::AReg(_))) =>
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

fn add_prefix(v: &mut Variant, prefix: u16) {
    v.bytes.splice(..0, prefix.to_be_bytes());
    for fix in &mut v.fixups {
        fix.offset += 2;
    }
}

// A bit-field suffix is part of the same operand as the register it
// applies to. Leave the offset and width register numbers unbanked.
fn reg_part(p: &[Token]) -> &[Token] {
    match p.iter().position(|t| t.is_punct(Punct::LBrace)) {
        Some(end) => &p[..end],
        None => p,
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
        let p = reg_part(p);
        if let Some(name) = register_text(cx, p)
            && let Some(reg) = number(&name, 'e')
        {
            if reg >= 24 {
                return None;
            }
            let bank = 1 + (reg >> 3);
            // PRM p. 14. Single-register instructions (including the
            // DBcc counter) read BB, and must also set AA to that bank.
            prefix |= if parts.len() == 1 {
                bank << 2 | bank
            } else if i + 1 == parts.len() {
                bank
            } else {
                bank << 2
            };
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

// DBcc.L has a 32-bit counter, still with a 16-bit displacement.
fn decrement(cx: &mut AsmCtx<'_>, cpu: Cpu, cond: u8, parts: &[&[Token]]) -> Option<Vec<Variant>> {
    let [counter, target] = parts else {
        return None;
    };
    let n = vector_reg(cx, counter)?;
    let addr = operand::single(cx, target)?;
    let Mode::Abs(v) = addr.mode else { return None };
    if !addr.brace.is_empty() {
        return None;
    }
    let mut out = branch::dbcc(
        cond,
        (n & 7) as u8,
        cpu,
        true,
        v.e,
        cx.constant(v.e).is_some(),
        addr.span,
    );
    if n >= 8 {
        for variant in &mut out {
            add_prefix(variant, 0x7100 | ((n >> 3) * 5));
        }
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
    let result = if cpu.has(APOLLO_FPU)
        && let Some(code) = fpu::native_opcode(op, parts.len())
    {
        fpu::native(cx, cpu, code, size, &parts)
    } else if matches!(op, "floadi" | "fstorei" | "fmoverz" | "fmoveurz") {
        fpu::transfer(cx, cpu, op, size, &parts)
    } else if op == "fmove"
        && matches!(size, "d" | "x")
        && let [src, dst] = parts.as_slice()
        && let Some(a) = fpu::fp_number(cx, src)
        && let Some(b) = vector_reg(cx, dst)
        && (b < 8 || (size == "d" && a < 8))
    {
        // With .x, an E destination defaults to the FP register.
        fpu::transfer(cx, cpu, op, size, &parts)
    } else if op.starts_with("fdb") {
        fpu::decrement(cx, cpu, op, size, req)
    } else if size == "l"
        && let Some(insn::Kind::DBcc(cond)) = insn::base(op).map(|d| d.kind)
    {
        decrement(cx, cpu, cond, &parts)
    } else if matches!(size, "s2" | "b2")
        && let Some(insn::Kind::Bcc(_, false)) = insn::base(op).map(|d| d.kind)
    {
        let mnemonic = cx.interner.intern(&format!("{op}.s"));
        arch.assemble(cx, &InsnRequest { mnemonic, ..*req })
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
    } else if matches!(op, "maac" | "msac" | "maaac" | "masac" | "mssac") {
        extended::mac(cx, cpu, op, size, &parts)
    } else if matches!(op, "moveh" | "movs" | "movz" | "move2" | "movz2") {
        extended::transfer(cx, cpu, op, size, &parts)
    } else if let Some(form) = extended::block_form(op) {
        if !size.is_empty() {
            None
        } else {
            extended::block(cx, cpu, form, &parts, req)
        }
    } else if op == "touch" {
        match (size, parts.as_slice()) {
            ("", [addr]) => touch(cx, cpu, addr),
            _ => None,
        }
    } else if matches!(op, "tex" | "tex8" | "tex16" | "tex24" | "rex") {
        texture::assemble(cx, op, size, &parts)
    } else if let Some(form) = ammx::lookup(op) {
        ammx::assemble(cx, cpu, form, size, &parts)
    } else {
        let has_reg = |pieces: &[&[Token]], prefix| {
            pieces.iter().any(|p| {
                register_text(cx, reg_part(p)).is_some_and(|s| number(&s, prefix).is_some())
            })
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
        if fpu::bankable(op) && (parts.len() == 3 || has_reg(&parts, 'e')) {
            fpu::floating(arch, cx, op, size, req, &parts)
        } else {
            use insn::Kind::*;
            // Resolve GNU compact size spellings (e.g. addil) too.
            let resolved = insn::resolve(name).ok().map(|(d, sz, _)| (d.kind, sz));
            let kind = resolved.map(|(kind, _)| kind);
            let operands = if matches!(kind, Some(DBcc(_))) {
                &parts[..parts.len().min(1)]
            } else {
                &parts
            };
            let ordinary = matches!(
                kind,
                Some(
                    Move | MoveA
                        | MoveQ
                        | Lea
                        | Swap
                        | Ext
                        | ExtB
                        | Unary(_)
                        | Tst
                        | AddSub(_)
                        | Immed(_)
                        | Quick(_)
                        | Cmp
                        | Logic(_)
                        | Eor
                        | Shift(..)
                        | Bit(_)
                        | Scc(_)
                        | DBcc(_)
                        | Bf(_, insn::BfShape::Ea)
                )
            );
            if parts.len() == 3
                && let Some((kind, size)) = resolved
                && fusion::supports(kind)
            {
                fusion::assemble(arch, cx, req, &parts, kind, size)
            } else if let Some((kind @ (MulDiv(..) | DivL(_)), Some('l'))) = resolved {
                extended::mul_div(cx, cpu, kind, &parts)
            } else if matches!(kind, Some(MulDiv(..))) && has_reg(operands, 'e') {
                // The word forms have no extension word for an E register.
                None
            } else if (scalar_op || ordinary) && has_reg(operands, 'e') {
                if cpu.has(NEA) && !has_reg(operands, 'b') && op == "movex" {
                    extended::transfer(cx, cpu, op, size, &parts)
                } else if cpu.has(NEA)
                    && let Some((Move, size)) = resolved
                    && extended::nea_move_eligible(cx, &parts)
                {
                    extended::nea_move(cx, cpu, size, &parts)
                } else {
                    banked(arch, cx, req, operands)
                }
            } else if (scalar_op || ordinary) && has_reg(operands, 'b') {
                breg(cx, cpu, op, size, &parts)
            } else if scalar_op {
                scalar(cx, cpu, op, size, req)
            } else {
                return None;
            }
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
