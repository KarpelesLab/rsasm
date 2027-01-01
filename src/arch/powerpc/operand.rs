//! PowerPC operand parsing.
//!
//! The grammar is small. An operand is a register name, an expression, or a
//! displaced memory reference `expr(base)`. What makes it interesting is that
//! most operands are written as bare numbers: in `add 3, 4, 5` the `3` is a
//! register, in `addi 3, 4, 5` the last `5` is an immediate, and nothing about
//! the token says which. So the parser does not classify — it records what it
//! saw, and [`super::encode`] reads each operand as the field the instruction
//! form asks for.

use super::reg::{self, Reg};
use crate::arch::AsmCtx;
use crate::cursor::Cursor;
use crate::expr::ExprRef;
use crate::lexer::{Punct, TokKind};
use crate::source::Span;

/// A `d(rA)` memory reference. `rA` is written as a register or a bare number,
/// and the number 0 means "no base", not "r0" — the ISA reads the RA field
/// that way for every load and store.
#[derive(Copy, Clone, Debug)]
pub struct Mem {
    /// Absent for `(r4)`, which means a zero displacement.
    pub disp: Option<ExprRef>,
    pub base: Value,
    pub base_span: Span,
}

/// Bare numbers usually name PowerPC registers. Keep them inline until
/// the form asks for an expression, so register-only instructions add no
/// nodes to the expression arena.
#[derive(Copy, Clone, Debug)]
pub enum Value {
    Reg(Reg),
    Number(u32),
    Expr(ExprRef),
}

#[derive(Copy, Clone, Debug)]
pub enum OperandKind {
    Value(Value),
    Mem(Mem),
}

#[derive(Copy, Clone, Debug)]
pub struct Operand {
    pub kind: OperandKind,
    pub span: Span,
}

impl Operand {
    pub fn describe(&self) -> String {
        match self.kind {
            OperandKind::Value(Value::Reg(r)) => format!("register `{}`", reg::describe(r)),
            OperandKind::Value(Value::Expr(_) | Value::Number(_)) => "an expression".into(),
            OperandKind::Mem(_) => "a memory operand".into(),
        }
    }
}

/// Parses the comma-separated operand list of one instruction.
pub fn parse_list(cx: &mut AsmCtx<'_>, cur: &Cursor<'_>) -> Option<Vec<Operand>> {
    if cur.at_end() {
        return Some(Vec::new());
    }
    // The expression and memory parsers already stop at a top-level
    // comma. Consume it here to avoid a second scan and a vector of slices.
    let mut pc = cur.clone();
    let mut out = Vec::with_capacity(cur.rest().len().div_ceil(2).min(5));
    loop {
        if pc.at_end() || pc.check_punct(Punct::Comma) {
            cx.error(pc.peek().span, "empty operand");
            return None;
        }
        out.push(parse_one(cx, &mut pc)?);
        if pc.at_end() {
            break;
        }
        if pc.eat_punct(Punct::Comma).is_none() {
            cx.error(pc.peek().span, "unexpected token after operand");
            return None;
        }
    }
    Some(out)
}

fn parse_one(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<Operand> {
    let start = cur.peek().span;

    if let TokKind::Int(n) = cur.peek().kind
        && let Ok(n) = u32::try_from(n)
        && matches!(
            cur.nth(1).kind,
            TokKind::Eol | TokKind::Eof | TokKind::Punct(Punct::Comma)
        )
    {
        cur.advance();
        return Some(Operand {
            kind: OperandKind::Value(Value::Number(n)),
            span: start,
        });
    }
    // A suffix such as @got, @notoc or an explicit addend makes even
    // r2 or f1 an expression. A register must occupy the entire operand.
    if (matches!(
        cur.nth(1).kind,
        TokKind::Eol | TokKind::Eof | TokKind::Punct(Punct::Comma)
    ) || cur.check_punct(Punct::Percent))
        && let Some(r) = try_register(cx, cur)
    {
        return Some(Operand {
            kind: OperandKind::Value(Value::Reg(r)),
            span: start,
        });
    }

    // `(rA)` with no displacement.
    if cur.check_punct(Punct::LParen) && looks_like_base(cx, cur, 1) {
        let (base, base_span, end) = parse_base(cx, cur)?;
        return Some(Operand {
            kind: OperandKind::Mem(Mem {
                disp: None,
                base,
                base_span,
            }),
            span: start.to(end),
        });
    }

    let e = {
        let mut p = cx.expr_parser();
        p.parse(cur)?
    };
    let end = cx.exprs.span(e);

    // A `(` directly after the expression makes this `d(rA)`. Anything else
    // that follows is the caller's problem to report.
    if cur.check_punct(Punct::LParen) {
        let (base, base_span, mut close) = parse_base(cx, cur)?;
        // A TLS marker belongs to the argument, but the PLT modifier
        // in `bl __tls_get_addr(x@tlsgd)@plt+32768` describes the call.
        // Resume the target expression only for this special operand.
        let e = if cur.check_punct(Punct::At)
            && matches!(cx.exprs.get(e).kind, crate::expr::ExprKind::Sym(n) if cx.name(n) == "__tls_get_addr")
            && matches!(base, Value::Expr(_))
        {
            let target = cx.expr_parser().parse_infix(cur, e, 0)?;
            close = cx.exprs.span(target);
            target
        } else {
            e
        };
        return Some(Operand {
            kind: OperandKind::Mem(Mem {
                disp: Some(e),
                base,
                base_span,
            }),
            span: start.to(close),
        });
    }

    Some(Operand {
        kind: OperandKind::Value(Value::Expr(e)),
        span: start.to(end),
    })
}

/// True when the token `n` places ahead could open the base of `(rA)`.
///
/// Without this check a leading `(` would be taken for a parenthesised
/// expression, and `(2+3)*4` as an operand would be misread as a memory
/// reference with base 2.
fn looks_like_base(cx: &AsmCtx<'_>, cur: &Cursor<'_>, n: usize) -> bool {
    let closes = cur.nth(n + 1).is_punct(Punct::RParen);
    match cur.nth(n).kind {
        TokKind::Int(_) => closes,
        TokKind::Ident(name) => closes && reg::parse(cx.name(name)).is_some(),
        TokKind::Punct(Punct::Percent) => true,
        _ => false,
    }
}

/// Parses `(rA)` starting at the `(`, returning the base and the span of the
/// closing paren.
fn parse_base(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<(Value, Span, Span)> {
    let open = cur.advance();
    let base_start = cur.peek().span;
    let base = if let TokKind::Int(n) = cur.peek().kind
        && let Ok(n) = u32::try_from(n)
        && cur.nth(1).is_punct(Punct::RParen)
    {
        cur.advance();
        Value::Number(n)
    } else if !cur.nth(1).is_punct(Punct::At)
        && let Some(r) = try_register(cx, cur)
    {
        Value::Reg(r)
    } else {
        Value::Expr(cx.expr_parser().parse(cur)?)
    };
    let base_span = base_start.to(cur.nth(0).span.shrink_to_lo());
    let close = cur.peek();
    if cur.eat_punct(Punct::RParen).is_none() {
        cx.error(
            open.span.to(close.span),
            "expected `)` to close a memory operand",
        );
        return None;
    }
    Some((base, base_span, close.span))
}

/// Consumes a register name if one is next: `r3`, or `%r3` for sources that
/// carry the AT&T sigil.
fn try_register(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<Reg> {
    let save = cur.pos();
    cur.eat_punct(Punct::Percent);
    if let TokKind::Ident(n) = cur.peek().kind
        && let Some(r) = reg::parse(cx.name(n))
    {
        cur.advance();
        return Some(r);
    }
    cur.set_pos(save);
    None
}
