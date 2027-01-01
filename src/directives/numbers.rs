//! GAS numeric constructors wider than the expression engine or requiring
//! a decimal point. Consume the original spelling, before any conversion to
//! a signed 64-bit integer.

use crate::arch::Endian;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::float::Format;
use crate::source::Span;

fn octa(value: &str) -> Option<u128> {
    let negative = value.starts_with('-');
    let value = value.strip_prefix(['-', '+']).unwrap_or(value).trim_start();
    let (base, digits) = match value.as_bytes() {
        [b'0', b'x' | b'X', ..] => (16, &value[2..]),
        [b'0', b'b' | b'B', ..] => (2, &value[2..]),
        [b'0', b'o' | b'O', ..] => (8, &value[2..]),
        [b'0', ..] => (8, value),
        _ => (10, value),
    };
    if !digits.as_bytes().first()?.is_ascii_hexdigit() {
        return None;
    }
    let n = u128::from_str_radix(digits, base).ok()?;
    Some(if negative { n.wrapping_neg() } else { n })
}

fn flonum(value: &str) -> &str {
    // GNU as flonums can carry a marker before the sign.
    match value.as_bytes() {
        [
            b'0',
            b'e' | b'E' | b'f' | b'F' | b'd' | b'D' | b't' | b'T' | b'h' | b'H',
            ..,
        ] => &value[2..],
        _ => value,
    }
}

impl Assembler {
    pub(super) fn numeric_literals(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        format: Option<Format>,
    ) -> bool {
        if cur.at_end() {
            return true;
        }
        let args = cur.comma_slices();
        cur.set_pos(cur.all().len());
        if self.in_absolute {
            self.diags
                .error(span, "cannot store floats in the absolute section");
            return true;
        }
        let width = format.map_or(16, Format::width);
        self.map_data();
        if format.is_some() && self.arch.aligns_data() {
            self.align_data(width as u64, span);
        }
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        if self.check_nobits(span) {
            return true;
        }
        let order = self.arch.endian();
        let out = &mut self.sections[self.cur.0 as usize].data_run(span).bytes;
        for arg in args {
            let (Some(first), Some(last)) = (arg.first(), arg.last()) else {
                self.diags.error(span, "missing numeric literal");
                break;
            };
            let location = first.span.to(last.span);
            let raw = self.sm.span_text(location);
            let parsed = match format {
                Some(f) => f.parse(flonum(raw)),
                None => octa(raw),
            };
            let Some(n) = parsed else {
                let msg = if format.is_some() {
                    "invalid floating-point literal"
                } else {
                    "expected a 128-bit integer literal"
                };
                self.diags.error(location, msg);
                break;
            };
            match order {
                Endian::Little => out.extend_from_slice(&n.to_le_bytes()[..width]),
                Endian::Big => out.extend_from_slice(&n.to_be_bytes()[16 - width..]),
            }
        }
        true
    }
}
