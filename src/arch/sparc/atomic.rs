//! SPARC V9 A.9, A.32 and Appendix G. CASA's ASI follows the address
//! without a comma. MEMBAR accepts an OR of symbolic barrier masks.

use super::encode::{self, I_BIT, OP_ALU, OP_MEM};
use super::operand::{Addr, Offset, OperandKind, OperandParser};
use crate::arch::AsmCtx;
use crate::cursor::Cursor;
use crate::lexer::Punct;

fn unsigned(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>, max: u32, what: &str) -> Option<u32> {
    let e = cx.expr_parser().parse(cur)?;
    let n = cx
        .constant(e)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v <= max);
    if n.is_none() {
        cx.error(
            cx.exprs.span(e),
            format!("{what} must be a constant in 0..{max}"),
        );
    }
    n
}

pub(super) fn membar(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<u32> {
    let mask = if cur.check_punct(Punct::Hash) {
        let mut bits = 0;
        loop {
            let tok = cur.peek();
            if cur.eat_punct(Punct::Hash).is_none() || cur.peek().ident().is_none() {
                cx.error(tok.span, "expected a named barrier such as `#LoadLoad`");
                return None;
            }
            let name = cur.advance();
            bits |= match cx.name(name.ident()?).to_ascii_lowercase().as_str() {
                "loadload" => 1,
                "storeload" => 2,
                "loadstore" => 4,
                "storestore" => 8,
                "lookaside" => 16,
                "memissue" => 32,
                "sync" => 64,
                _ => {
                    cx.error(name.span, "unknown SPARC memory barrier");
                    return None;
                }
            };
            if cur.eat_punct(Punct::Pipe).is_none() {
                break;
            }
        }
        bits
    } else {
        unsigned(cx, cur, 127, "memory barrier mask")?
    };
    if !cur.at_end() {
        cx.error(
            cur.peek().span,
            "unexpected token after memory barrier mask",
        );
        return None;
    }
    Some(encode::format3(OP_ALU, 0, 0x28, 15, I_BIT | mask))
}

/// Bit 13 selects the ASI register. An immediate ASI occupies bits 12..5.
fn address_space(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<u32> {
    if cur.eat_punct(Punct::Percent).is_some() {
        let tok = cur.peek();
        if tok
            .ident()
            .is_some_and(|n| cx.name(n).eq_ignore_ascii_case("asi"))
        {
            cur.advance();
            return Some(I_BIT);
        }
        cx.error(tok.span, "expected `%asi` or an address space identifier");
        return None;
    }
    if cur.eat_punct(Punct::Hash).is_none() {
        return unsigned(cx, cur, 255, "address space identifier").map(|n| n << 5);
    }
    let tok = cur.peek();
    let Some(name) = tok.ident() else {
        cx.error(tok.span, "expected an address space name after `#`");
        return None;
    };
    cur.advance();
    let asi = match cx.name(name).to_ascii_uppercase().as_str() {
        "ASI_AIUP" | "ASI_AS_IF_USER_PRIMARY" => 0x10,
        "ASI_AIUS" | "ASI_AS_IF_USER_SECONDARY" => 0x11,
        "ASI_AIUP_L" | "ASI_AS_IF_USER_PRIMARY_LITTLE" => 0x18,
        "ASI_AIUS_L" | "ASI_AS_IF_USER_SECONDARY_LITTLE" => 0x19,
        "ASI_P" | "ASI_PRIMARY" => 0x80,
        "ASI_S" | "ASI_SECONDARY" => 0x81,
        "ASI_PNF" | "ASI_PRIMARY_NOFAULT" => 0x82,
        "ASI_SNF" | "ASI_SECONDARY_NOFAULT" => 0x83,
        "ASI_P_L" | "ASI_PRIMARY_LITTLE" => 0x88,
        "ASI_S_L" | "ASI_SECONDARY_LITTLE" => 0x89,
        "ASI_PNF_L" | "ASI_PRIMARY_NOFAULT_LITTLE" => 0x8a,
        "ASI_SNF_L" | "ASI_SECONDARY_NOFAULT_LITTLE" => 0x8b,
        _ => {
            cx.error(tok.span, "unknown SPARC address space identifier");
            return None;
        }
    };
    Some(asi << 5)
}

pub(super) fn cas(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>, mnemonic: &str) -> Option<u32> {
    let address = OperandParser { cx }.parse(cur)?;
    let OperandKind::Mem(Addr {
        base,
        offset: Offset::None,
    }) = address.kind
    else {
        cx.error(
            address.span,
            "compare and swap requires a single register in brackets",
        );
        return None;
    };
    let asi = match mnemonic {
        "cas" | "casx" => 0x80 << 5,
        "casl" | "casxl" => 0x88 << 5,
        _ => address_space(cx, cur)?,
    };
    if cur.eat_punct(Punct::Comma).is_none() {
        cx.error(
            cur.peek().span,
            "expected a comma before the comparison register",
        );
        return None;
    }
    let operands = OperandParser { cx }.parse_list(cur)?;
    let [compare, swap] = operands.as_slice() else {
        cx.error(
            cur.remaining_span(),
            "compare and swap requires two data registers",
        );
        return None;
    };
    let rs2 = encode::int_reg(cx, compare, "comparison")?;
    let rd = encode::int_reg(cx, swap, "swap")?;
    let op3 = if mnemonic.starts_with("casx") {
        0x3e
    } else {
        0x3c
    };
    Some(encode::format3(
        OP_MEM,
        u32::from(rd.num),
        op3,
        u32::from(base.num),
        asi | u32::from(rs2.num),
    ))
}
