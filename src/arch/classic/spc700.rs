//! Sony SPC700. Each row covers columns 0 and 4..F of the opcode map.
//! Columns 1, 2 and 3 encode a table number or bit number in the high nibble.
use super::*;
use crate::expr::{BinOp, ExprKind};

#[rustfmt::skip]
const ROWS: [[&str;13];16] = [
    ["nop","or a,d","or a,w","or a,(x)","or a,[d+x]","or a,#","or d,d","or1 c,b","asl d","asl w","push psw","tset1 w","brk"],
    ["bpl r","or a,d+x","or a,w+x","or a,w+y","or a,[d]+y","or d,#","or (x),(y)","decw d","asl d+x","asl a","dec x","cmp x,w","jmp [w+x]"],
    ["clrp","and a,d","and a,w","and a,(x)","and a,[d+x]","and a,#","and d,d","or1 c,/b","rol d","rol w","push a","cbne d,r","bra r"],
    ["bmi r","and a,d+x","and a,w+x","and a,w+y","and a,[d]+y","and d,#","and (x),(y)","incw d","rol d+x","rol a","inc x","cmp x,d","call w"],
    ["setp","eor a,d","eor a,w","eor a,(x)","eor a,[d+x]","eor a,#","eor d,d","and1 c,b","lsr d","lsr w","push x","tclr1 w","pcall p"],
    ["bvc r","eor a,d+x","eor a,w+x","eor a,w+y","eor a,[d]+y","eor d,#","eor (x),(y)","cmpw ya,d","lsr d+x","lsr a","mov x,a","cmp y,w","jmp w"],
    ["clrc","cmp a,d","cmp a,w","cmp a,(x)","cmp a,[d+x]","cmp a,#","cmp d,d","and1 c,/b","ror d","ror w","push y","dbnz d,r","ret"],
    ["bvs r","cmp a,d+x","cmp a,w+x","cmp a,w+y","cmp a,[d]+y","cmp d,#","cmp (x),(y)","addw ya,d","ror d+x","ror a","mov a,x","cmp y,d","reti"],
    ["setc","adc a,d","adc a,w","adc a,(x)","adc a,[d+x]","adc a,#","adc d,d","eor1 c,b","dec d","dec w","mov y,#","pop psw","mov d,#"],
    ["bcc r","adc a,d+x","adc a,w+x","adc a,w+y","adc a,[d]+y","adc d,#","adc (x),(y)","subw ya,d","dec d+x","dec a","mov x,sp","div ya,x","xcn a"],
    ["ei","sbc a,d","sbc a,w","sbc a,(x)","sbc a,[d+x]","sbc a,#","sbc d,d","mov1 c,b","inc d","inc w","cmp y,#","pop a","mov (x)+,a"],
    ["bcs r","sbc a,d+x","sbc a,w+x","sbc a,w+y","sbc a,[d]+y","sbc d,#","sbc (x),(y)","movw ya,d","inc d+x","inc a","mov sp,x","das a","mov a,(x)+"],
    ["di","mov d,a","mov w,a","mov (x),a","mov [d+x],a","cmp x,#","mov w,x","mov1 b,c","mov d,y","mov w,y","mov x,#","pop x","mul ya"],
    ["bne r","mov d+x,a","mov w+x,a","mov w+y,a","mov [d]+y,a","mov d,x","mov d+y,x","movw d,ya","mov d+x,y","dec y","mov a,y","cbne d+x,r","daa a"],
    ["clrv","mov a,d","mov a,w","mov a,(x)","mov a,[d+x]","mov a,#","mov x,w","not1 b","mov y,d","mov y,w","notc","pop y","sleep"],
    ["beq r","mov a,d+x","mov a,w+x","mov a,w+y","mov a,[d]+y","mov x,d","mov x,d+y","mov d,d","mov y,d+x","inc y","mov y,a","dbnz y,r","stop"],
];

fn forms(m: &str) -> impl Iterator<Item = (u8, &'static str)> {
    ROWS.iter().enumerate().flat_map(move |(row, forms)| {
        forms.iter().enumerate().filter_map(move |(k, &form)| {
            let (name, mode) = form.split_once(' ').unwrap_or((form, ""));
            (name == m).then_some(((16 * row + if k == 0 { 0 } else { k + 3 }) as u8, mode))
        })
    })
}

pub(super) fn known(m: &str) -> bool {
    matches!(m, "p0" | "p1" | "tcall" | "set1" | "clr1" | "bbs" | "bbc")
        || forms(m).next().is_some()
}

struct Arg<'a> {
    mode: &'static str,
    value: &'a [Token],
    wide: bool,
}

impl<'a> Arg<'a> {
    fn parse(cx: &AsmCtx<'_>, ts: &'a [Token]) -> Self {
        let reg = |t: &Token, s: &str| {
            t.ident()
                .is_some_and(|n| cx.name(n).eq_ignore_ascii_case(s))
        };
        let is = |t: &Token, p| t.is_punct(p);
        use Punct::*;
        let (mode, value) = match ts {
            [r] if reg(r, "a") => ("a", ts),
            [r] if reg(r, "x") => ("x", ts),
            [r] if reg(r, "y") => ("y", ts),
            [r] if reg(r, "ya") => ("ya", ts),
            [r] if reg(r, "psw") => ("psw", ts),
            [r] if reg(r, "sp") => ("sp", ts),
            [r] if reg(r, "c") => ("c", ts),
            [l, r, b] if is(l, LParen) && is(b, RParen) && reg(r, "x") => ("(x)", ts),
            [l, r, b] if is(l, LParen) && is(b, RParen) && reg(r, "y") => ("(y)", ts),
            [l, r, b, p] if is(l, LParen) && is(b, RParen) && reg(r, "x") && is(p, Plus) => {
                ("(x)+", ts)
            }
            [l, v @ .., p, r, b]
                if is(l, LBracket) && is(b, RBracket) && is(p, Plus) && reg(r, "x") =>
            {
                ("[d+x]", v)
            }
            [l, v @ .., b, p, r]
                if is(l, LBracket) && is(b, RBracket) && is(p, Plus) && reg(r, "y") =>
            {
                ("[d]+y", v)
            }
            [t, v @ ..] if is(t, Hash) => ("#", v),
            [t, v @ ..] if is(t, Slash) => ("/b", v),
            [v @ .., p, r] if is(p, Plus) && reg(r, "x") => ("d+x", v),
            [v @ .., p, r] if is(p, Plus) && reg(r, "y") => ("d+y", v),
            _ => ("d", ts),
        };
        if let [bang, value @ ..] = value
            && is(bang, Bang)
            && matches!(mode, "d" | "d+x" | "d+y" | "[d+x]")
        {
            Self {
                mode,
                value,
                wide: true,
            }
        } else {
            Self {
                mode,
                value,
                wide: false,
            }
        }
    }

    fn accepts(&self, kind: &str) -> bool {
        match kind {
            // A named bit number such as `.pin` lexes as a single name.
            // Let the expression parser recognize the separator.
            "b" => self.mode == "d" && !self.wide,
            "w" => self.mode == "d",
            "w+x" => self.mode == "d+x",
            "w+y" => self.mode == "d+y",
            "[w+x]" => self.mode == "[d+x]",
            "r" | "p" => self.mode == "d" && !self.wide,
            _ => kind == self.mode && !self.wide,
        }
    }
}

fn direct(cx: &mut AsmCtx<'_>, v: &mut Variant, e: ExprRef, span: Span) {
    let e = if cx.state.private != 0 {
        let page = cx.exprs.int(256, span);
        cx.exprs.alloc(ExprKind::Binary(BinOp::Sub, e, page), span)
    } else {
        e
    };
    append(v, e, FixupKind::data(1).with_limits(0, 255), span)
}

fn bit(cx: &mut AsmCtx<'_>, v: &mut Variant, ts: &[Token], span: Span, dp: bool) -> Option<()> {
    let mut cur = crate::cursor::Cursor::new(ts);
    let (e, n) = cx.expr_parser().parse_bit_operand(&mut cur)?;
    let Some(n) = n else {
        cx.error(span, "expected address.bit");
        return None;
    };
    if !cur.at_end() {
        cx.error(
            cur.remaining_span(),
            "unexpected tokens after the bit number",
        );
        return None;
    }
    if dp {
        field(
            v,
            0,
            n,
            FixupKind::data(1)
                .with_limits(0, 7)
                .scatter(|w, x| w | ((x as u64) << 5)),
            span,
        );
        direct(cx, v, e, span);
    } else {
        append(v, e, FixupKind::data(2).with_limits(0, 8191), span);
        field(
            v,
            1,
            n,
            FixupKind::data(2)
                .with_limits(0, 7)
                .scatter(|w, x| w | ((x as u64) << 13)),
            span,
        );
    }
    Some(())
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str) -> Encoding {
    let args = operands(i.operands);
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, i.span, m);
    if matches!(m, "p0" | "p1") && args.is_empty() {
        cx.state.private = u64::from(m == "p1");
        return Some(vec![Variant::new(vec![])]);
    }
    if m == "tcall" {
        let [n] = args.as_slice() else { return bad(cx) };
        let mut v = Variant::new(vec![1]);
        let e = expr_of(cx, n, i.span)?;
        field(
            &mut v,
            0,
            e,
            FixupKind::data(1)
                .with_limits(0, 15)
                .scatter(|w, x| w | ((x as u64) << 4)),
            i.span,
        );
        return Some(vec![v]);
    }
    if matches!(m, "set1" | "clr1" | "bbs" | "bbc") {
        let op = match m {
            "set1" => 2,
            "clr1" => 0x12,
            "bbs" => 3,
            _ => 0x13,
        };
        if args.len() != 1 + (op & 1) as usize {
            return bad(cx);
        }
        let mut v = Variant::new(vec![op]);
        bit(cx, &mut v, args[0], i.span, true)?;
        if let Some(t) = args.get(1) {
            let e = expr_of(cx, t, i.span)?;
            append(&mut v, e, FixupKind::pcrel(1, 1), i.span);
        }
        return Some(vec![v]);
    }
    let args: Vec<_> = args.iter().map(|a| Arg::parse(cx, a)).collect();
    let mut variants = Vec::new();
    for (op, pattern) in forms(m) {
        let mut modes = pattern.split_terminator(',');
        if !args
            .iter()
            .all(|arg| modes.next().is_some_and(|mode| arg.accepts(mode)))
            || modes.next().is_some()
        {
            continue;
        }
        let mut v = Variant::new(vec![op]);
        // DP-to-DP and immediate-to-DP instructions store the source first.
        let reversed = matches!(pattern, "d,d" | "d,#");
        let fields = pattern.split_terminator(',').zip(args.iter());
        for (j, (kind, arg)) in fields.enumerate() {
            let (kind, arg) = if reversed {
                (args[1 - j].mode, &args[1 - j])
            } else {
                (kind, arg)
            };
            let ts = arg.value;
            let span = span_of(ts, i.span);
            let k = match kind {
                "b" | "/b" => {
                    bit(cx, &mut v, ts, span, false)?;
                    continue;
                }
                "d" | "d+x" | "d+y" | "[d+x]" | "[d]+y" => {
                    let e = expr_of(cx, ts, span)?;
                    direct(cx, &mut v, e, span);
                    continue;
                }
                "w" | "w+x" | "w+y" | "[w+x]" => FixupKind::data(2).with_limits(0, 65535),
                "r" => FixupKind::pcrel(1, 1),
                "p" => FixupKind::data(1).with_limits(0, 255),
                "#" => FixupKind::data(1),
                _ => continue,
            };
            let e = expr_of(cx, ts, span)?;
            append(&mut v, e, k, span);
        }
        variants.push(v);
    }
    if variants.is_empty() {
        return bad(cx);
    }
    variants.sort_by_key(|v| v.bytes.len());
    Some(variants)
}
