//! GAS numeric constructors wider than the expression engine or requiring
//! a decimal point. Consume the original spelling, before any conversion to
//! a signed 64-bit integer.

use crate::arch::Endian;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::float::Format;
use crate::lexer::Punct;
use crate::section::SectionKind;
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

/// The 68881 keeps an unused 16-bit word between the exponent and
/// significand. The other extended formats pack the same 80 bits.
fn float_bits(format: Format, raw: &str, padded: bool) -> Option<u128> {
    let bits = format.parse(flonum(raw))?;
    Some(if padded {
        ((bits >> 64) << 80) | u128::from(bits as u64)
    } else {
        bits
    })
}

impl Assembler {
    pub(super) fn gas_extended_float(&self) -> bool {
        // GNU targets whose floating-point parser accepts format 'x'.
        matches!(
            self.arch.elf_machine(),
            2 | 3 | 4 | 8 | 40 | 42 | 43 | 62 | 183 | 243
        )
    }

    /// `.ds.x`, `.ds.p` and an omitted `.dcb.x` fill use the storage
    /// size. An explicit `.dcb.x` fill uses the actual encoded length.
    pub(super) fn extended_storage_width(&self) -> u8 {
        if matches!(self.arch.elf_machine(), 3 | 62) {
            10
        } else {
            12
        }
    }

    /// `.ds` repeats integers, even with a floating-point size suffix.
    /// Only `.dcb.s`, `.dcb.d` and `.dcb.x` parse a floating-point fill.
    pub(super) fn gas_repeat_data(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        width: u8,
        format: Option<Format>,
    ) {
        let Some(e) = self.parse_expr(cur) else {
            return;
        };
        let Some(count) = self.eval_absolute(e, "repeat count") else {
            return;
        };
        if !(0..=(1 << 24)).contains(&count) {
            self.diags
                .error(span, format!("repeat count {count} is out of range"));
            cur.set_pos(cur.all().len());
            return;
        }
        let mut width = usize::from(width);
        let bits = if cur.eat_punct(Punct::Comma).is_none() {
            0
        } else if let Some(format) = format {
            let at = cur.remaining_span();
            cur.set_pos(cur.all().len());
            let extended = matches!(format, Format::Extended);
            if extended && !self.gas_extended_float() {
                self.diags.error(
                    span,
                    "target does not support extended floating-point literals",
                );
                return;
            }
            let padded = extended && self.arch.elf_machine() == 4;
            width = if padded { 12 } else { format.width() };
            let raw = self.sm.span_text(at);
            let Some(bits) = float_bits(format, if raw.is_empty() { "0" } else { raw }, padded)
            else {
                self.diags.error(at, "invalid floating-point literal");
                return;
            };
            bits
        } else if cur.at_end() {
            self.diags
                .warning(span, "zero assumed for missing expression");
            0
        } else if width > 8
            && let Some(n) = octa(self.sm.span_text(cur.remaining_span()))
        {
            // Retain the leading zeros of 0xffffffffffffffff as distinct
            // from -1, even when a storage unit exceeds the word size.
            cur.set_pos(cur.all().len());
            n
        } else {
            let Some(e) = self.parse_expr(cur) else {
                return;
            };
            let Some(n) = self.eval_absolute(e, "fill value") else {
                return;
            };
            n as u128
        };
        // GAS floating-point fills are output fragments. They leave the
        // absolute counter unchanged. Integer fills use absolute_space.
        if self.in_absolute || count == 0 {
            return;
        }
        let size = width * count as usize;
        self.map_data();
        if self.section(self.cur).kind == SectionKind::Nobits {
            if format.is_none() && bits != 0 {
                self.diags.warning(
                    span,
                    "ignoring fill value in a section with no file contents",
                );
            }
            let n = self.exprs.int(size as u64, span);
            self.reserve_zeros(n, span);
            return;
        }
        let unit = match self.arch.endian() {
            Endian::Little => bits.to_le_bytes()[..width].to_vec(),
            Endian::Big => bits.to_be_bytes()[16 - width..].to_vec(),
        };
        self.emit_pattern(unit, size, span);
    }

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
        let padded = matches!(format, Some(Format::Extended)) && self.arch.elf_machine() == 4;
        let width = if padded {
            12
        } else {
            format.map_or(16, Format::width)
        };
        self.map_data();
        // GAS does not use the integer alignment hook for floating
        // literals, even on SuperH.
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
                Some(f) => float_bits(f, raw, padded),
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
