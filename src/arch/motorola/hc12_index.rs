//! CPU12 indexed postbytes (CPU12RG, tables 1 and 2).
use super::*;
use crate::lexer::{Punct, Token};
use crate::section::FixupKind;
use crate::source::Span;

/// Extra sign tokens denote updates. With no update the offset may be
/// a register, an expression, or empty for a five-bit zero.
fn base_register(cx: &AsmCtx<'_>, t: &[Token]) -> Option<(u8, Option<(bool, bool)>)> {
    let (r, update) = match t {
        [r] => (r, None),
        [sign, r] if sign.is_punct(Punct::Plus) || sign.is_punct(Punct::Minus) => {
            (r, Some((false, sign.is_punct(Punct::Plus))))
        }
        [r, sign] if sign.is_punct(Punct::Plus) || sign.is_punct(Punct::Minus) => {
            (r, Some((true, sign.is_punct(Punct::Plus))))
        }
        _ => return None,
    };
    let rr = match cx.name(r.ident()?).to_ascii_lowercase().as_str() {
        "x" => 0,
        "y" => 1,
        "s" | "sp" => 2,
        "pc" | "p" | "pcr" => 3,
        _ => return None,
    };
    Some((rr, update))
}

pub(super) fn is_base(cx: &AsmCtx<'_>, t: &[Token]) -> bool {
    base_register(cx, t).is_some()
}

pub(super) struct Index<'a> {
    offset: &'a [Token],
    base: &'a [Token],
    pub indirect: bool,
    /// TBL, ETBL and MOV only admit the one-byte postbyte forms.
    pub single: bool,
    /// Number of bytes from the end of this operand to the CPU's PC
    /// reference, including the original HC12 MOV instruction queue bias.
    pub tail: i8,
}

impl<'a> Index<'a> {
    pub fn new(offset: &'a [Token], base: &'a [Token]) -> Self {
        Self {
            offset,
            base,
            indirect: false,
            single: false,
            tail: 0,
        }
    }

    pub fn encode(self, cx: &mut AsmCtx<'_>, mut v: Variant, span: Span) -> Option<Vec<Variant>> {
        let Some((rr, change)) = base_register(cx, self.base) else {
            cx.error(
                span_of(self.base, span),
                "expected X, Y, SP or PC as index register",
            );
            return None;
        };
        if let Some((post, increment)) = change {
            if self.indirect || rr == 3 {
                cx.error(span, "auto-update requires X, Y or SP without indirection");
                return None;
            }
            let e = expr_of(cx, self.offset, span)?;
            let Some(step @ 1..=8) = cx.constant(e) else {
                cx.error(
                    span,
                    "auto-update requires a constant step from 1 through 8",
                );
                return None;
            };
            let bits = if increment { step - 1 } else { 16 - step };
            v.bytes
                .push((rr << 6) | 0x20 | (u8::from(post) << 4) | bits as u8);
            return Some(vec![v]);
        }
        let wide = 0xe0 | rr << 3;
        if self.offset.is_empty() {
            if self.indirect {
                cx.error(span, "indirect addressing requires a displacement or D");
                return None;
            }
            v.bytes.push(rr << 6);
            return Some(vec![v]);
        }
        let acc = match sole_ident(cx, self.offset).as_deref() {
            Some("a") => Some(4),
            Some("b") => Some(5),
            Some("d") => Some(6),
            _ => None,
        };
        if let Some(code) = acc {
            if self.indirect && code != 6 {
                cx.error(span, "indirect accumulator indexing requires D");
                return None;
            }
            v.bytes.push(wide | code | u8::from(self.indirect));
            return Some(vec![v]);
        }
        let (want, t) = size(self.offset);
        if self.indirect && want == Size::Short || self.single && want != Size::Auto {
            cx.error(
                span,
                "requested index width is unavailable for this instruction",
            );
            return None;
        }
        let e = expr_of(cx, t, span)?;
        let kind = |width: u8| {
            if rr == 3 {
                FixupKind::pcrel(width, width as i8 + self.tail)
            } else {
                FixupKind::data(width)
            }
        };
        let mut variants = Vec::new();
        let pos = v.bytes.len();
        if !self.indirect && want == Size::Auto {
            let mut small = v.clone();
            let k = kind(1)
                .signed()
                .with_field(5, 1)
                .scatter(|word, n| word | (n as u64 & 31));
            field(&mut small, e, k, span);
            small.bytes[pos] = rr << 6;
            variants.push(small);
        }
        if !self.indirect && !self.single && want != Size::Long {
            let mut medium = v.clone();
            let k = kind(2)
                .signed()
                .with_field(9, 1)
                .scatter(|word, n| word | (n as u64 & 0x1ff));
            field(&mut medium, e, k, span);
            medium.bytes[pos] = wide;
            variants.push(medium);
        }
        if !self.single && want != Size::Short {
            v.bytes.push(wide | 2 | u8::from(self.indirect));
            field(&mut v, e, kind(2), span);
            variants.push(v);
        }
        Some(variants)
    }
}
