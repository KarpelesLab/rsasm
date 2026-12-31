//! DEC PDP-11/40 Processor Handbook, chapters 3 and 4. Use octal for
//! instruction words so the two three-bit parts of each address are visible.
mod fp11;

use super::*;

fn reg(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u16> {
    let n = sole_ident(cx, arg)?;
    if cx.dialect == Dialect::Macro11 {
        return n.strip_prefix('%')?.parse().ok().filter(|&r| r <= 7);
    }
    Some(match n.as_str() {
        "sp" => 6,
        "pc" => 7,
        _ => reg_num(&n, 7)? as u16,
    })
}

fn address(cx: &mut AsmCtx<'_>, v: &mut Variant, arg: &[Token], span: Span) -> Option<u16> {
    let (deferred, ts) = match arg {
        [at, rest @ ..] if at.is_punct(Punct::At) => (true, rest),
        _ => (false, arg),
    };
    let indirect = if deferred { 8 } else { 0 };
    if let Some(r) = reg(cx, ts) {
        return Some(indirect | r);
    }
    let (mode, value, kind) = match ts {
        [hash, imm @ ..] if hash.is_punct(Punct::Hash) => {
            (0o27 | indirect, imm, FixupKind::data(2))
        }
        [a, r, b, plus]
            if a.is_punct(Punct::LParen)
                && b.is_punct(Punct::RParen)
                && plus.is_punct(Punct::Plus) =>
        {
            let Some(r) = reg(cx, std::slice::from_ref(r)) else {
                cx.error(span, "expected an autoincrement register");
                return None;
            };
            return Some(0o20 | indirect | r);
        }
        [offset @ .., a, r, b]
            if a.is_punct(Punct::LParen)
                && b.is_punct(Punct::RParen)
                && reg(cx, std::slice::from_ref(r)).is_some() =>
        {
            let r = reg(cx, std::slice::from_ref(r))?;
            if offset.is_empty() && !deferred {
                return Some(0o10 | r);
            }
            if matches!(offset,[t] if t.is_punct(Punct::Minus)) {
                return Some(0o40 | indirect | r);
            }
            if offset.is_empty() {
                // @(Rn) needs a zero displacement in indexed deferred mode.
                v.bytes.extend([0, 0]);
                return Some(0o70 | r);
            }
            (0o60 | indirect | r, offset, FixupKind::data(2))
        }
        // MACRO-11 .ENABL AMA changes mode 67 to absolute mode 37.
        // An explicitly deferred operand still uses mode 77.
        _ if !deferred && cx.dialect == Dialect::Macro11 && cx.state.private != 0 => {
            (0o37, ts, FixupKind::data(2))
        }
        // The PC has advanced past this particular extension word when
        // the processor evaluates the offset. Source comes before destination.
        // The 16-bit PC wraps. Either direction around the address
        // space is reachable through the full 16-bit displacement.
        _ => (
            0o67 | indirect,
            ts,
            FixupKind::pcrel(2, 2).with_field(17, 1),
        ),
    };
    let e = expr_of(cx, value, span)?;
    append(v, e, kind, span_of(value, span));
    Some(mode)
}

fn one(word: u16) -> Encoding {
    Some(vec![Variant::new(word.to_le_bytes().to_vec())])
}

pub(super) fn encode(cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>, m: &str) -> Encoding {
    let args = operands(i.operands);
    let bad = |cx: &mut AsmCtx<'_>| bad_operands(cx, i.span, m);
    let mut v = Variant::new(vec![0, 0]);
    let mut word: u16;
    if args.is_empty() {
        return one(match m {
            "halt" => 0,
            "wait" => 1,
            "rti" => 2,
            "bpt" => 3,
            "iot" => 4,
            "reset" => 5,
            "rtt" => 6,
            "mfpt" => 7,
            "nop" => 0o240,
            "clc" => 0o241,
            "clv" => 0o242,
            "clz" => 0o244,
            "cln" => 0o250,
            "ccc" => 0o257,
            "sec" => 0o261,
            "sev" => 0o262,
            "sez" => 0o264,
            "sen" => 0o270,
            "scc" => 0o277,
            "return" => 0o207,
            "cfcc" => 0o170000,
            "setf" => 0o170001,
            "seti" => 0o170002,
            "setd" => 0o170011,
            "setl" => 0o170012,
            "emt" => 0o104000,
            "trap" => 0o104400,
            _ => return bad(cx),
        });
    }
    if let [arg] = args.as_slice() {
        if let Some(base) = match m {
            "br" => Some(0o400),
            "bne" => Some(0o1000),
            "beq" => Some(0o1400),
            "bge" => Some(0o2000),
            "blt" => Some(0o2400),
            "bgt" => Some(0o3000),
            "ble" => Some(0o3400),
            "bpl" => Some(0o100000),
            "bmi" => Some(0o100400),
            "bhi" => Some(0o101000),
            "blos" => Some(0o101400),
            "bvc" => Some(0o102000),
            "bvs" => Some(0o102400),
            "bcc" | "bhis" => Some(0o103000),
            "bcs" | "blo" => Some(0o103400),
            _ => None,
        } {
            word = base;
            let e = expr_of(cx, arg, i.span)?;
            let kind = FixupKind::pcrel(2, 2)
                .with_field(9, 2)
                .scatter(|w, x| w | ((x as u64 >> 1) & 255));
            field(&mut v, 0, e, kind, i.span);
        } else if matches!(m, "emt" | "trap" | "mark" | "spl") {
            let (base, max) = match m {
                "emt" => (0o104000, 255),
                "trap" => (0o104400, 255),
                "mark" => (0o6400, 63),
                _ => (0o230, 7),
            };
            word = base;
            let e = expr_of(cx, immediate(arg), i.span)?;
            field(
                &mut v,
                0,
                e,
                FixupKind::data(2)
                    .with_limits(0, max)
                    .scatter(|w, x| w | x as u64),
                i.span,
            );
        } else if matches!(m, "rts" | "fadd" | "fsub" | "fmul" | "fdiv") {
            let Some(r) = reg(cx, arg) else {
                return bad(cx);
            };
            return one(r | match m {
                "rts" => 0o200,
                "fadd" => 0o75000,
                "fsub" => 0o75010,
                "fmul" => 0o75020,
                _ => 0o75030,
            });
        } else {
            word = match m {
                "jmp" => 0o100,
                "swab" => 0o300,
                "call" => 0o4700,
                "mfpi" => 0o6500,
                "mtpi" => 0o6600,
                "sxt" => 0o6700,
                "mtps" => 0o106400,
                "mfpd" => 0o106500,
                "mtpd" => 0o106600,
                "mfps" => 0o106700,
                _ => {
                    let ops = [
                        "clr", "com", "inc", "dec", "neg", "adc", "sbc", "tst", "ror", "rol",
                        "asr", "asl",
                    ];
                    let (stem, byte) = match m.strip_suffix('b') {
                        Some(s) => (s, 0o100000),
                        _ => (m, 0),
                    };
                    let Some(k) = ops.iter().position(|&s| s == stem) else {
                        return fp11::encode(cx, v, m, &args, i.span);
                    };
                    byte | (0o5000 + (k as u16) * 0o100)
                }
            };
            let mode = address(cx, &mut v, arg, i.span)?;
            if matches!(m, "jmp" | "call") && mode < 8 {
                return bad(cx);
            }
            word |= mode;
        }
    } else if let [a, b] = args.as_slice() {
        word = match m {
            "sob" => {
                let Some(r) = reg(cx, a) else { return bad(cx) };
                let e = expr_of(cx, b, i.span)?;
                let k = FixupKind::pcrel(2, 2)
                    .with_field(8, 2)
                    .with_limits(-126, 0)
                    .scatter(|w, x| w | ((-x / 2) as u64));
                field(&mut v, 0, e, k, i.span);
                0o77000 | (r << 6)
            }
            "jsr" | "xor" => {
                let Some(r) = reg(cx, a) else { return bad(cx) };
                let mode = address(cx, &mut v, b, i.span)?;
                if m == "jsr" && mode < 8 {
                    return bad(cx);
                }
                (if m == "jsr" { 0o4000 } else { 0o74000 }) | (r << 6) | mode
            }
            "mul" | "div" | "ash" | "ashc" => {
                let Some(r) = reg(cx, b) else { return bad(cx) };
                if matches!(m, "div" | "ashc") && r % 2 != 0 {
                    cx.error(i.span, "expected an even register for a register pair");
                    return None;
                }
                let base = match m {
                    "mul" => 0o70000,
                    "div" => 0o71000,
                    "ash" => 0o72000,
                    _ => 0o73000,
                };
                base | (r << 6) | address(cx, &mut v, a, i.span)?
            }
            _ => {
                let base = match m {
                    "mov" => 0o010000,
                    "cmp" => 0o020000,
                    "bit" => 0o030000,
                    "bic" => 0o040000,
                    "bis" => 0o050000,
                    "add" => 0o060000,
                    "movb" => 0o110000,
                    "cmpb" => 0o120000,
                    "bitb" => 0o130000,
                    "bicb" => 0o140000,
                    "bisb" => 0o150000,
                    "sub" => 0o160000,
                    _ => return fp11::encode(cx, v, m, &args, i.span),
                };
                let src = address(cx, &mut v, a, i.span)?;
                base | (src << 6) | address(cx, &mut v, b, i.span)?
            }
        }
    } else {
        return bad(cx);
    }
    v.bytes[..2].copy_from_slice(&word.to_le_bytes());
    Some(vec![v])
}
