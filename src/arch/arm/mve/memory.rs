//! MVE vector loads and stores. Addressing modes select different
//! encodings, including different positions for the element width.
//! Widths in this file are log2(bytes) as in the instruction diagrams.

use super::{encode, q};
use crate::arch::arm::operand::{Operand, OperandKind, Parser, VecKind};
use crate::arch::arm::reg;
use crate::arch::{AsmCtx, InsnRequest};
use crate::lexer::Punct;
use crate::source::Span;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Index {
    Offset,
    Pre,
    Post,
}

enum Address {
    Contiguous {
        rn: u32,
        offset: i64,
        index: Index,
    },
    VectorBase {
        qn: u32,
        offset: i64,
        writeback: bool,
    },
    VectorOffset {
        rn: u32,
        qm: u32,
        shift: i64,
    },
}

fn address(cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<(Operand, Address)> {
    let mut cur = req.cursor();
    let mut parser = Parser { cx, suffixes: &[] };
    let first = parser.parse_one(&mut cur)?;
    if first.writeback
        || cur.eat_punct(Punct::Comma).is_none()
        || cur.eat_punct(Punct::LBracket).is_none()
    {
        parser.cx.error(
            cur.peek().span,
            "expected a bracketed address after the vector operand",
        );
        return None;
    }
    let base = parser.parse_one(&mut cur)?;
    let mut offset = None;
    let mut qm = None;
    let mut shift = 0;
    if cur.eat_punct(Punct::Comma).is_some() {
        let op = parser.parse_one(&mut cur)?;
        if op.vec().is_some() && !op.writeback {
            qm = Some(q(parser.cx, &op)?);
            if cur.eat_punct(Punct::Comma).is_some() {
                if !cur
                    .peek()
                    .ident()
                    .is_some_and(|s| parser.cx.name(s).eq_ignore_ascii_case("uxtw"))
                {
                    parser.cx.error(
                        cur.peek().span,
                        "expected UXTW before the vector offset scale",
                    );
                    return None;
                }
                cur.advance();
                let scale = parser.parse_one(&mut cur)?;
                shift = encode::imm_of(parser.cx, &scale)?;
            }
        } else {
            offset = Some(encode::imm_of(parser.cx, &op)?);
        }
    }
    if cur.eat_punct(Punct::RBracket).is_none() {
        parser
            .cx
            .error(cur.peek().span, "expected `]` after the vector address");
        return None;
    }
    let index = if cur.eat_punct(Punct::Bang).is_some() {
        Index::Pre
    } else if cur.eat_punct(Punct::Comma).is_some() {
        if offset.is_some() || qm.is_some() {
            parser
                .cx
                .error(cur.peek().span, "cannot combine pre- and post-indexing");
            return None;
        }
        let op = parser.parse_one(&mut cur)?;
        offset = Some(encode::imm_of(parser.cx, &op)?);
        Index::Post
    } else {
        Index::Offset
    };
    if !cur.at_end() || base.writeback {
        parser.cx.error(
            req.span,
            "unexpected operand or writeback in vector address",
        );
        return None;
    }
    let offset = offset.unwrap_or(0);
    let addr = if base.vec().is_some() {
        if qm.is_some() || index == Index::Post {
            parser.cx.error(
                base.span,
                "a vector base takes an optional immediate inside the brackets",
            );
            return None;
        }
        Address::VectorBase {
            qn: q(parser.cx, &base)?,
            offset,
            writeback: index == Index::Pre,
        }
    } else {
        let r = encode::reg_of(parser.cx, &base)?;
        if r == reg::PC || (r == reg::SP && index != Index::Offset) {
            parser.cx.error(
                base.span,
                "PC cannot be a vector base and SP cannot be written back",
            );
            return None;
        }
        let rn = u32::from(r);
        if let Some(qm) = qm {
            if index != Index::Offset {
                parser
                    .cx
                    .error(base.span, "a vector offset does not allow writeback");
                return None;
            }
            Address::VectorOffset { rn, qm, shift }
        } else {
            Address::Contiguous { rn, offset, index }
        }
    };
    Some((first, addr))
}

/// A seven-bit unsigned magnitude counts memory elements. U, bit 23,
/// selects addition. GNU as treats a written -0 as zero in MVE addresses.
fn displacement(cx: &mut AsmCtx<'_>, span: Span, n: i64, size: u32) -> Option<u32> {
    let scale = 1u64 << size;
    let m = n.unsigned_abs();
    if !m.is_multiple_of(scale) || m / scale > 127 {
        let limit = scale * 127;
        cx.error(
            span,
            format!("expected a multiple of {scale} bytes between -{limit} and {limit}"),
        );
        return None;
    }
    Some((u32::from(n >= 0) << 23) | (m / scale) as u32)
}

fn structure(
    cx: &mut AsmCtx<'_>,
    name: &str,
    element: u32,
    list: &Operand,
    addr: Address,
    predicated: bool,
) -> Option<u32> {
    let part = match name {
        "vld20" | "vst20" | "vld40" | "vst40" => 0,
        "vld21" | "vst21" | "vld41" | "vst41" => 1,
        "vld42" | "vst42" => 2,
        "vld43" | "vst43" => 3,
        _ => {
            cx.error(
                list.span,
                "expected a structure transfer part 20, 21 or 40 through 43",
            );
            return None;
        }
    };
    if predicated || element > 2 {
        cx.error(
            list.span,
            "structure transfers require .8, .16 or .32 outside VPT",
        );
        return None;
    }
    let n = if name.contains('4') { 4 } else { 2 };
    let OperandKind::VecList {
        kind: VecKind::Q,
        first,
        count,
        lane: None,
        spaced: false,
        all: false,
        ..
    } = list.kind
    else {
        cx.error(list.span, "expected a list of consecutive Q registers");
        return None;
    };
    if count != n || first + count > 8 {
        cx.error(
            list.span,
            format!("expected {n} consecutive registers in q0-q7"),
        );
        return None;
    }
    let Address::Contiguous {
        rn,
        offset: 0,
        index: index @ (Index::Pre | Index::Offset),
    } = addr
    else {
        cx.error(list.span, "expected [Rn] or [Rn]! for a structure transfer");
        return None;
    };
    Some(
        0xfc80_1e00
            | (u32::from(index == Index::Pre) << 21)
            | (u32::from(name.starts_with("vld")) << 20)
            | (rn << 16)
            | (u32::from(first) << 13)
            | (element << 7)
            | (part << 5)
            | u32::from(n == 4),
    )
}

pub(super) fn assemble(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    name: &str,
    ty: &str,
    predicated: bool,
) -> Option<u32> {
    let span = req.mnemonic_span;
    let (kind, width) = if let Some(width) = ty.strip_prefix(['s', 'u', 'i', 'p', 'f']) {
        (&ty[..1], width)
    } else {
        ("", ty)
    };
    let element = match width {
        "8" => 0,
        "16" => 1,
        "32" => 2,
        "64" => 3,
        _ => {
            cx.error(span, "expected an element size of 8, 16, 32 or 64");
            return None;
        }
    };
    let (first, addr) = address(cx, req)?;
    let size = match name {
        "vldrb" | "vstrb" => 0,
        "vldrh" | "vstrh" => 1,
        "vldrw" | "vstrw" => 2,
        "vldrd" | "vstrd" => 3,
        _ => return structure(cx, name, element, &first, addr, predicated),
    };
    let load = name.starts_with("vld");
    let extend = element != size;
    if element < size || (extend && element == 3) || (load && extend && !matches!(kind, "s" | "u"))
    {
        cx.error(
            span,
            "invalid transfer width or missing signedness for a widening load",
        );
        return None;
    }
    let qd = q(cx, &first)?;
    let word = 0xec00_0e00 | (u32::from(load) << 20) | (qd << 13);
    Some(match addr {
        Address::Contiguous { rn, offset, index } => {
            if size == 3 || (extend && rn > 7) {
                cx.error(span,"contiguous transfers use at most 32 bits and require r0-r7 when changing width");
                return None;
            }
            let mode = if extend {
                (u32::from(load && kind == "u") << 28) | (size << 19)
            } else {
                1 << 12
            };
            word | mode
                | (u32::from(index != Index::Post) << 24)
                | (u32::from(index != Index::Offset) << 21)
                | (rn << 16)
                | (element << 7)
                | displacement(cx, req.span, offset, size)?
        }
        Address::VectorOffset { rn, qm, shift } => {
            if load && qm == qd {
                cx.error(
                    first.span,
                    "the load destination must differ from the vector offset",
                );
                return None;
            }
            if shift != 0 && shift != i64::from(size) {
                cx.error(span, format!("the UXTW shift for this access is #{size}"));
                return None;
            }
            word | (u32::from(load && (!extend || kind == "u")) << 28)
                | (1 << 23)
                | (rn << 16)
                | (element << 7)
                | ((size & 2) << 5)
                | ((size & 1) << 4)
                | (qm << 1)
                | u32::from(shift != 0)
        }
        Address::VectorBase {
            qn,
            offset,
            writeback,
        } => {
            if size < 2 || extend || (load && qn == qd) {
                cx.error(
                    span,
                    "a vector base needs a 32- or 64-bit transfer with a distinct load destination",
                );
                return None;
            }
            word | 0x1100_1000
                | (u32::from(writeback) << 21)
                | (qn << 17)
                | ((size - 2) << 8)
                | displacement(cx, req.span, offset, size)?
        }
    })
}
