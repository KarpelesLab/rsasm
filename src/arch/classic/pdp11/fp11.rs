//! DEC PDP-11 Architecture Handbook (1983), ch. 6. Instructions share
//! their F/D and I/L encodings. The FPS mode bits select the precision.
use super::*;

// The two-bit AC field selects AC0..AC3. The six-bit address field
// also admits AC4 and AC5 in mode 0, but only for floating operands.
fn accumulator(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u16> {
    let [t] = arg else { return None };
    match cx.name(t.ident()?).as_bytes() {
        [b'a' | b'A', b'c' | b'C', n @ b'0'..=b'9'] => Some((n - b'0') as u16),
        _ => None,
    }
}

enum Operand {
    Src,
    Dst,
    FloatSrc,
    FloatDst,
}

pub(super) fn encode(
    cx: &mut AsmCtx<'_>,
    mut v: Variant,
    m: &str,
    args: &[&[Token]],
    span: Span,
) -> Encoding {
    use Operand::*;
    let (base, op) = match m {
        "ldfps" => (0o170100, Src),
        "stfps" => (0o170200, Dst),
        "stst" => (0o170300, Dst),
        "clrf" | "clrd" => (0o170400, FloatDst),
        "tstf" | "tstd" => (0o170500, FloatSrc),
        "absf" | "absd" => (0o170600, FloatDst),
        "negf" | "negd" => (0o170700, FloatDst),
        "mulf" | "muld" => (0o171000, FloatSrc),
        "modf" | "modd" => (0o171400, FloatSrc),
        "addf" | "addd" => (0o172000, FloatSrc),
        "ldf" | "ldd" => (0o172400, FloatSrc),
        "subf" | "subd" => (0o173000, FloatSrc),
        "cmpf" | "cmpd" => (0o173400, FloatSrc),
        "stf" | "std" => (0o174000, FloatDst),
        "divf" | "divd" => (0o174400, FloatSrc),
        "stexp" => (0o175000, Dst),
        "stcfi" | "stcfl" | "stcdi" | "stcdl" => (0o175400, Dst),
        "stcfd" | "stcdf" => (0o176000, FloatDst),
        "ldexp" => (0o176400, Src),
        "ldcif" | "ldclf" | "ldcid" | "ldcld" => (0o177000, Src),
        "ldcfd" | "ldcdf" => (0o177400, FloatSrc),
        _ => return bad_operands(cx, span, m),
    };
    let store = matches!(op, Dst | FloatDst);
    let (arg, ac) = match args {
        [arg] if base < 0o171000 => (*arg, 0),
        [a, b] if base >= 0o171000 => {
            let (acc, arg) = if store { (*a, *b) } else { (*b, *a) };
            let Some(n @ 0..=3) = accumulator(cx, acc) else {
                cx.error(span_of(acc, span), "expected accumulator AC0 to AC3");
                return None;
            };
            (arg, n)
        }
        _ => return bad_operands(cx, span, m),
    };
    let span = span_of(arg, span);
    let floating = matches!(op, FloatSrc | FloatDst);
    let mode = if let Some(n) = accumulator(cx, arg) {
        if !floating || n > 5 {
            return bad_operands(cx, span, m);
        }
        n
    } else if floating && reg(cx, arg).is_some() {
        cx.error(span, "expected AC0 to AC5 or a memory operand");
        return None;
    } else if store && arg.first().is_some_and(|t| t.is_punct(Punct::Hash)) {
        cx.error(span, "expected a writable destination");
        return None;
    } else if floating
        && let [hash, rest @ ..] = arg
        && hash.is_punct(Punct::Hash)
        && let Some((value, number)) = literal(cx.sources.span_text(span_of(rest, span)))
    {
        let Some(word) = immediate_word(value, number) else {
            cx.error(span, "invalid or out-of-range FP11 floating literal");
            return None;
        };
        v.bytes.extend(word.to_le_bytes());
        0o27
    } else {
        address(cx, &mut v, arg, span)?
    };
    let word = base | (ac << 6) | mode;
    v.bytes[..2].copy_from_slice(&word.to_le_bytes());
    Some(vec![v])
}

// Preserve ordinary integer expressions as literal 16-bit words. A
// decimal point or DEC's ^F prefix selects a floating-point value.
fn literal(text: &str) -> Option<(f64, &str)> {
    let number = text
        .strip_prefix("^F")
        .or_else(|| text.strip_prefix("^f"))
        .or_else(|| text.contains('.').then_some(text))?;
    Some((number.parse().ok()?, number))
}

// PDP-11/45 Handbook (1973), §§7.4 and 7.7. PC autoincrement loads
// only the high word even for doubles. Normalize to 0.5 <= |f| < 1,
// bias by 128, then round the seven stored fraction bits, allowing
// carry into the exponent.
fn immediate_word(value: f64, number: &str) -> Option<u16> {
    if value == 0.0 {
        // A nonzero significand can underflow even during decimal parsing.
        let significand = number.split(['e', 'E']).next()?;
        return (!significand.bytes().any(|b| matches!(b, b'1'..=b'9'))).then_some(0);
    }
    let bits = value.to_bits();
    let sign = (bits >> 48) as u16 & 0x8000;
    let exponent = ((bits >> 52) & 0x7ff) as i32 - 1023 + 129;
    if !(1..=255).contains(&exponent) {
        return None;
    }
    let fraction = (((bits >> 44) & 0xff) as u16 + 1) >> 1;
    let magnitude = ((exponent as u16) << 7) + fraction;
    (magnitude <= 0x7fff).then_some(sign | magnitude)
}
