//! Processor and coprocessor state shared by successive 68k statements.

use crate::arch::AsmCtx;
use crate::cursor::Cursor;
use crate::lexer::Punct;

pub(super) fn fopt(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) {
    let option = cur.advance();
    if !option
        .ident()
        .is_some_and(|n| cx.name(n).eq_ignore_ascii_case("id"))
        || cur.eat_punct(Punct::Eq).is_none()
    {
        cx.error(option.span, "expected `.fopt id=number`");
        cur.set_pos(cur.all().len());
        return;
    }
    if let Some(id) = coprocessor_id(cx, cur) {
        cx.state.private = id;
    }
}

fn coprocessor_id(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<u64> {
    let span = cur.remaining_span();
    let expr = cx.expr_parser().parse(cur)?;
    match cx.constant(expr) {
        Some(v @ 0..=7) => Some(v as u64),
        _ => {
            cx.error(
                span,
                "FPU coprocessor ID must be a constant from 0 through 7",
            );
            None
        }
    }
}
