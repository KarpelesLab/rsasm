//! W65C816S data sheet, tables 6-4 and 6-5. The W65C802 executes the
//! same instructions but does not expose the bank address on its pins.

use super::*;

const A16: u64 = 1;
const I16: u64 = 2;

pub(crate) fn directive(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> bool {
    match name {
        ".a8" | ".as" => cx.state.features &= !A16,
        ".a16" | ".al" => cx.state.features |= A16,
        ".i8" | ".x8" | ".xs" => cx.state.features &= !I16,
        ".i16" | ".x16" | ".xl" => cx.state.features |= I16,
        ".longa" | ".longi" => {
            let mask = if name == ".longa" { A16 } else { I16 };
            let token = cur.advance();
            match token
                .ident()
                .map(|n| cx.name(n).to_ascii_lowercase())
                .as_deref()
            {
                Some("on") => cx.state.features |= mask,
                Some("off") => cx.state.features &= !mask,
                _ => cx.error(token.span, "expected on or off"),
            }
        }
        ".setdp" => {
            let span = cur.remaining_span();
            if let Some(e) = cx.expr_parser().parse(cur) {
                match cx.constant(e) {
                    Some(addr @ 0..=65535) => cx.state.private = addr as u64,
                    _ => cx.error(span, "expected a 16-bit direct page address"),
                }
            }
        }
        _ => return false,
    }
    true
}

// REP/SEP change flags at run time. Only declarations in the source decide
// immediate field widths. In particular, REP and SEP themselves take one byte.
pub(super) fn wide(cx: &AsmCtx<'_>, mnemonic: &str) -> bool {
    match mnemonic {
        "pea" => true,
        "ldx" | "ldy" | "cpx" | "cpy" => cx.state.features & I16 != 0,
        "bit" => cx.state.features & A16 != 0,
        m => G1_OPS.contains(&m) && cx.state.features & A16 != 0,
    }
}

pub(super) const ROWS: &[(&str, Mode, u8)] = &[
    ("brk", Imm, 0),
    ("brk", Zp, 0),
    ("cop", Imm, 2),
    ("cop", Zp, 2),
    ("cop", Imp, 2),
    ("phd", Imp, 0x0b),
    ("tcs", Imp, 0x1b),
    ("tas", Imp, 0x1b),
    ("jsl", Long, 0x22),
    ("jsr", Long, 0x22),
    ("pld", Imp, 0x2b),
    ("tsc", Imp, 0x3b),
    ("tsa", Imp, 0x3b),
    ("wdm", Imm, 0x42),
    ("wdm", Zp, 0x42),
    ("wdm", Imp, 0x42),
    ("phk", Imp, 0x4b),
    ("tcd", Imp, 0x5b),
    ("tad", Imp, 0x5b),
    ("jmp", Long, 0x5c),
    ("jml", Long, 0x5c),
    ("per", Rel16, 0x62),
    ("rtl", Imp, 0x6b),
    ("tdc", Imp, 0x7b),
    ("tda", Imp, 0x7b),
    ("brl", Rel16, 0x82),
    ("phb", Imp, 0x8b),
    ("txy", Imp, 0x9b),
    ("plb", Imp, 0xab),
    ("tyx", Imp, 0xbb),
    ("rep", Imm, 0xc2),
    ("pei", ZpInd, 0xd4),
    ("pei", Zp, 0xd4),
    ("jmp", AbsLongInd, 0xdc),
    ("jml", AbsLongInd, 0xdc),
    ("sep", Imm, 0xe2),
    ("xba", Imp, 0xeb),
    ("swa", Imp, 0xeb),
    ("pea", Imm, 0xf4),
    ("pea", Abs, 0xf4),
    ("xce", Imp, 0xfb),
    ("jsr", AbsIndX, 0xfc),
];

pub(super) fn block_move(
    cx: &mut AsmCtx<'_>,
    insn: &InsnRequest<'_>,
    name: &str,
) -> Option<Vec<Variant>> {
    let parts = common::operands(insn.operands);
    let [src, dst] = parts.as_slice() else {
        return common::bad_operands(cx, insn.span, name);
    };
    let mut enc = Enc::op(&[if name == "mvp" { 0x44 } else { 0x54 }]);
    // The destination bank goes first in memory. An immediate names just
    // the bank. An ordinary expression names an address in that bank.
    for &arg in [dst, src] {
        let span = common::span_of(arg, insn.span);
        let bank = if let [hash, value @ ..] = arg
            && hash.is_punct(Punct::Hash)
        {
            common::expr_of(cx, value, span)?
        } else {
            let e = common::expr_of(cx, arg, span)?;
            cx.exprs.alloc(ExprKind::Unary(UnOp::Bank, e), span)
        };
        enc.addr8(bank, span);
    }
    enc.done()
}
