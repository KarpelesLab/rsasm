//! GAS numeric constructors wider than the expression engine or requiring
//! a decimal point. Consume the original spelling, before any conversion to
//! a signed 64-bit integer.

use crate::arch::Endian;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::{BinOp, ExprKind, ExprRef, UnOp};
use crate::float::Format;
use crate::lexer::{Punct, TokKind};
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
    /// Report the original value even when it is wider than the word
    /// written by the ordinary expression evaluator.
    pub(super) fn truncate_data(
        &mut self,
        span: Span,
        size: u8,
        bits: u64,
        value: impl std::fmt::Display,
    ) -> u64 {
        let low = bits & (u64::MAX >> (64 - size * 8));
        self.diags
            .warning(span, format!("value {value} truncated to {low:#x}"));
        low
    }

    /// Recognize only a standalone bignum, with an optional sign. Leave
    /// invalid digits, expressions and relocations to the regular parser.
    pub(super) fn truncated_data_literal(
        &mut self,
        cur: &mut Cursor<'_>,
        size: u8,
    ) -> Option<ExprRef> {
        let signed = matches!(cur.peek().kind, TokKind::Punct(Punct::Plus | Punct::Minus));
        let token = cur.nth(usize::from(signed));
        let TokKind::BadNumber(_) = token.kind else {
            return None;
        };
        let count = usize::from(signed) + 1;
        let next = cur.nth(count);
        if (!next.is_eol() && !next.is_punct(Punct::Comma))
            || self.section(self.cur).kind == SectionKind::Nobits
        {
            return None;
        }
        let magnitude = octa(self.sm.span_text(token.span))?;
        if magnitude <= u128::from(u64::MAX) {
            return None;
        }
        let (prefix, bits) = if cur.check_punct(Punct::Minus) {
            ("-", magnitude.wrapping_neg())
        } else {
            ("", magnitude)
        };
        let span = cur.peek().span.to(token.span);
        let low = self.truncate_data(span, size, bits as u64, format_args!("{prefix}{magnitude}"));
        cur.set_pos(cur.pos() + count);
        Some(self.exprs.int(low, span))
    }

    pub(super) fn leb_literal(&mut self, cur: &mut Cursor<'_>, signed: bool, span: Span) -> bool {
        let Some((bits, negative)) = self.leb_literal_bits(cur, signed, false) else {
            return false;
        };
        self.leb_constant(bits, negative, signed, span);
        true
    }

    /// A plain literal retains its sign even when its magnitude exceeds
    /// i64::MAX. A negative ULEB of an ordinary word wraps at 64 bits.
    /// In a .cfi_escape wrapper the literal must fill the parentheses,
    /// and the closing parenthesis must end this operand.
    pub(crate) fn leb_literal_bits(
        &mut self,
        cur: &mut Cursor<'_>,
        signed: bool,
        wrapped: bool,
    ) -> Option<(u128, bool)> {
        let start = usize::from(wrapped);
        let first = cur.nth(start);
        let sign = matches!(first.kind, TokKind::Punct(Punct::Plus | Punct::Minus));
        let token = cur.nth(start + usize::from(sign));
        let end = start + usize::from(sign) + 1;
        if wrapped && !cur.nth(end).is_punct(Punct::RParen) {
            return None;
        }
        let next = cur.nth(end + start);
        if !next.is_eol() && !next.is_punct(Punct::Comma) {
            return None;
        }
        let mut bits = match token.kind {
            TokKind::Int(n) => u128::from(n),
            TokKind::BadNumber(_) => octa(self.sm.span_text(token.span)).unwrap_or_else(|| {
                self.diags
                    .error(token.span, "expected a 128-bit integer literal");
                0
            }),
            _ => return None,
        };
        let mut negative = first.is_punct(Punct::Minus) && bits != 0;
        cur.set_pos(cur.pos() + end + start);
        if negative {
            if !signed && bits <= u128::from(u64::MAX) {
                bits = u128::from((bits as u64).wrapping_neg());
                negative = false;
            } else {
                bits = bits.wrapping_neg();
            }
        } else if signed && bits > u128::from(u64::MAX) {
            // GNU as encodes bignums in 16-bit limbs. A leading 0xffff
            // gets a zero guard limb. Otherwise the top limb gives the sign.
            let shift = bits.leading_zeros() / 16 * 16;
            let top = (bits << shift >> 112) as u16;
            if (0x8000..0xffff).contains(&top) {
                negative = true;
                bits = ((bits << shift) as i128 >> shift) as u128;
            }
        }
        Some((bits, negative))
    }

    /// GAS reads an absolute symbol and an integer literal as unsigned
    /// words. Preserve their extra sign bit through negation and shifts.
    pub(crate) fn signed_leb_value(&self, e: ExprRef, n: i64) -> i128 {
        let unsigned = i128::from(n as u64);
        match self.exprs.get(e).kind {
            ExprKind::Int(_) | ExprKind::Sym(_) | ExprKind::SymId(_) => unsigned,
            ExprKind::Unary(UnOp::Plus, inner) => self.signed_leb_value(inner, n),
            ExprKind::Unary(UnOp::Neg, inner) => -self.signed_leb_value(inner, n.wrapping_neg()),
            ExprKind::Binary(op, left, right) => {
                match (&self.exprs.get(left).kind, &self.exprs.get(right).kind) {
                    (ExprKind::Int(a), ExprKind::Int(b)) if op == BinOp::Sub => {
                        i128::from(*a) - i128::from(*b)
                    }
                    (ExprKind::Int(_) | ExprKind::Sym(_), _)
                        if matches!(op, BinOp::Shl | BinOp::Shr) =>
                    {
                        unsigned
                    }
                    (ExprKind::Int(_) | ExprKind::Sym(_), ExprKind::Int(_) | ExprKind::Sym(_))
                        if op != BinOp::Sub =>
                    {
                        unsigned
                    }
                    _ => i128::from(n),
                }
            }
            _ => i128::from(n),
        }
    }

    /// Write a known constant into the current data run without creating
    /// a variable-sized fragment or a temporary vector per operand.
    pub(super) fn leb_constant(&mut self, bits: u128, negative: bool, signed: bool, span: Span) {
        if self.in_absolute {
            if bits != 0 {
                self.diags
                    .error(span, "cannot store a nonzero value in the absolute section");
            }
            self.absolute_offset = self.absolute_offset.wrapping_add(1);
            return;
        }
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        if self.section(self.cur).kind == SectionKind::Nobits {
            if bits == 0 {
                let one = self.exprs.int(1, span);
                self.reserve_zeros(one, span);
            } else {
                self.check_nobits(span);
            }
            return;
        }
        let out = &mut self.cur_section().data_run(span).bytes;
        Self::append_leb_constant(out, bits, negative, signed);
    }

    pub(crate) fn append_leb_constant(
        out: &mut Vec<u8>,
        mut bits: u128,
        negative: bool,
        signed: bool,
    ) {
        let extension = if negative { u128::MAX } else { 0 };
        // Negative bignums in `.uleb128` occupy all 20 GNU 16-bit limbs.
        let wide_unsigned = !signed && negative;
        for shift in (0..320).step_by(7) {
            let byte = (bits & 0x7f) as u8;
            bits = (bits >> 7) | (extension << 121);
            if wide_unsigned && shift + 7 >= 320 {
                out.push(byte & 0x1f);
                break;
            }
            if bits == extension && !wide_unsigned && (!signed || (byte & 0x40 != 0) == negative) {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }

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
