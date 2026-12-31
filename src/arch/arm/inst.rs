//! Literal ARM and Thumb instructions written as `.inst` directives.

use super::{THUMB_BITS, mve, thumb};
use crate::arch::{AsmCtx, Request};
use crate::cursor::Cursor;
use crate::lexer::Punct;
use crate::section::Variant;

pub(super) fn emit(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> Option<()> {
    if cur.at_end() {
        return Some(());
    }
    let thumb = cx.state.bits == THUMB_BITS;
    if !thumb && name != ".inst" {
        cx.error(
            cur.peek().span,
            "instruction width suffixes require Thumb mode",
        );
        return None;
    }
    let mut bytes = Vec::new();
    loop {
        let span = cur.peek().span;
        let expr = cx.expr_parser().parse(cur)?;
        let Some(value) = cx.constant(expr) else {
            cx.error(span, ".inst requires a constant expression");
            return None;
        };
        // GNU as treats the low 32 bits as an opcode. A Thumb-2
        // instruction starts with 11101, 11110 or 11111.
        let word = value as u32;
        if !thumb {
            bytes.extend(word.to_le_bytes());
        } else if name == ".inst.n" || (name == ".inst" && word < 0xe800) {
            let Ok(halfword) = u16::try_from(word) else {
                cx.error(span, ".inst.n expects a 16-bit instruction");
                return None;
            };
            bytes.extend(halfword.to_le_bytes());
        } else if name == ".inst.w" || word >= 0xe800_0000 {
            bytes.extend(word.rotate_left(16).to_le_bytes());
        } else {
            cx.error(
                span,
                "cannot determine Thumb instruction size, use .inst.n or .inst.w",
            );
            return None;
        }
        thumb::close_implicit_it(cx.state);
        thumb::advance_itstate(cx);
        mve::advance_predicate(cx);
        if cur.eat_punct(Punct::Comma).is_none() {
            break;
        }
    }
    cx.requests.push(Request::Emit {
        bytes: Variant::new(bytes),
        code: true,
    });
    Some(())
}
