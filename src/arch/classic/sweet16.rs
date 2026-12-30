//! Apple II ROM SWEET16. See Wozniak's SWEET16 instruction summary in
//! the Woz Wonderbook. The low nibble selects a register or a control op.
use super::*;

const CONTROL: [&str; 13] = [
    "rtn", "br", "bnc", "bc", "bp", "bm", "bz", "bnz", "bm1", "bnm1", "bk", "rs", "bs",
];
const REGISTER: [&str; 16] = [
    "", "set", "ld", "st", "ld", "st", "ldd", "std", "pop", "stp", "add", "sub", "popd", "cpr",
    "inr", "dcr",
];

pub(super) fn known(m: &str) -> bool {
    CONTROL.contains(&m) || REGISTER.contains(&m)
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str) -> Encoding {
    let args = operands(i.operands);
    if let Some(code) = CONTROL.iter().position(|&s| s == m) {
        let mut v = Variant::new(vec![code as u8]);
        match (code, args.as_slice()) {
            (0 | 10 | 11, []) => {}
            (1..=9 | 12, [arg]) => {
                let target = expr_of(cx, arg, i.span)?;
                append(&mut v, target, FixupKind::pcrel(1, 1), i.span);
            }
            _ => return bad_operands(cx, i.span, m),
        }
        return Some(vec![v]);
    }
    let Some(&first) = args.first() else {
        return bad_operands(cx, i.span, m);
    };
    let (indirect, reg) = match first {
        [at, reg @ ..] if at.is_punct(Punct::At) => (true, reg),
        _ => (false, first),
    };
    let code = (1..16).find(|&n| REGISTER[n] == m && matches!(n, 4..=9 | 12) == indirect);
    let number = match reg {
        [
            Token {
                kind: crate::lexer::TokKind::Int(n @ 0..=15),
                ..
            },
        ] => Some(*n as u8),
        _ => sole_ident(cx, reg).and_then(|s| reg_num(&s, 15)),
    };
    let (Some(code), Some(r)) = (code, number) else {
        return bad_operands(cx, i.span, m);
    };
    let mut v = Variant::new(vec![(code as u8) << 4 | r]);
    match (code, args.as_slice()) {
        (1, [_, arg]) => {
            let val = expr_of(cx, immediate(arg), i.span)?;
            append(&mut v, val, FixupKind::data(2), span_of(arg, i.span));
        }
        (2..=15, [_]) => {}
        _ => return bad_operands(cx, i.span, m),
    }
    Some(vec![v])
}
