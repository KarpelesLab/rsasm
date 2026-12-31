//! DEC PDP-11 Architecture Handbook (1983), ch. 6. Instructions share
//! their F/D and I/L encodings. The FPS mode bits select the precision.
use super::*;

// The two-bit AC field selects AC0..AC3. The six-bit address field
// also admits AC4 and AC5 in mode 0, but only for floating operands.
fn accumulator(cx: &AsmCtx<'_>, arg: &[Token]) -> Option<u16> {
    let [t] = arg else { return None };
    match cx.name(t.ident()?).as_bytes() {
        [b'a' | b'A', b'c' | b'C', n @ b'0'..=b'9'] => Some((n - b'0') as u16),
        [b'F' | b'f', n @ b'0'..=b'5'] if cx.dialect == Dialect::Macro11 => Some((n - b'0') as u16),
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
            let index = accumulator(cx, acc).or_else(|| {
                if cx.dialect == Dialect::Macro11 {
                    reg(cx, acc)
                } else {
                    None
                }
            });
            let Some(n @ 0..=3) = index else {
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
    } else if floating && let Some(n) = reg(cx, arg) {
        if cx.dialect != Dialect::Macro11 || n > 5 {
            cx.error(span, "expected AC0 to AC5 or a memory operand");
            return None;
        }
        n
    } else if store && arg.first().is_some_and(|t| t.is_punct(Punct::Hash)) {
        cx.error(span, "expected a writable destination");
        return None;
    } else if floating
        && cx.dialect != Dialect::Macro11
        && let [hash, rest @ ..] = arg
        && hash.is_punct(Punct::Hash)
        && let Some(number) = literal(cx.sources.span_text(span_of(rest, span)))
    {
        let Some(word) = crate::arch::dec_float::encode(number, 1, false) else {
            cx.error(span, "invalid or out-of-range FP11 floating literal");
            return None;
        };
        v.bytes.extend((word as u16).to_le_bytes());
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
fn literal(text: &str) -> Option<&str> {
    let number = text
        .strip_prefix("^F")
        .or_else(|| text.strip_prefix("^f"))
        .or_else(|| text.contains('.').then_some(text))?;
    // The decimal point could also belong to a local symbol.
    number.parse::<f64>().ok().map(|_| number)
}
