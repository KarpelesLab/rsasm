//! GNU absolute section. Its location counter advances immediately,
//! without reserving storage in an output section or creating fixups.

use crate::assembler::{Assembler, Location};
use crate::cursor::Cursor;
use crate::lexer::Punct;
use crate::source::Span;

impl Assembler {
    pub(super) fn dir_struct(&mut self, cur: &mut Cursor<'_>, name: &str, span: Span) {
        let offset = if cur.at_end() {
            0
        } else {
            let Some(e) = self.parse_expr(cur) else {
                return;
            };
            let Some(offset) = self.eval_absolute(e, "section offset") else {
                return;
            };
            offset as u64
        };
        // V850 and RH850 give `.offset` the meaning of `.org`.
        if name == ".offset" && matches!(self.arch.name(), "v850" | "rh850") {
            let target = self.exprs.int(offset, span);
            self.emit_org(target, 0, span);
            return;
        }
        self.set_location(Location::Absolute);
        self.absolute_offset = offset;
    }

    /// Integers of value zero reserve their own width. A zero LEB128
    /// occupies one byte in either encoding.
    pub(super) fn absolute_fields(
        &mut self,
        cur: &mut Cursor<'_>,
        size: u8,
        span: Span,
        aligned: bool,
        directive: &str,
    ) -> bool {
        let size = u64::from(size);
        if aligned && self.arch.aligns_data() && !self.absolute_offset.is_multiple_of(size) {
            self.diags
                .error(span, "misaligned data in absolute section");
        }
        while let Some(e) = self.parse_data_expr(cur, directive) {
            if self
                .eval_absolute(e, "value in absolute section")
                .is_some_and(|v| v != 0)
            {
                self.diags.error(
                    self.exprs.span(e),
                    "cannot store a nonzero value in the absolute section",
                );
            }
            self.absolute_offset = self.absolute_offset.wrapping_add(size);
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    pub(super) fn absolute_space(&mut self, cur: &mut Cursor<'_>, unit: u8, span: Span) {
        let Some(e) = self.parse_expr(cur) else {
            return;
        };
        let count = self.eval_absolute(e, "space allocation in absolute section");
        let fill = if cur.eat_punct(Punct::Comma).is_some() {
            self.parse_expr(cur)
        } else {
            None
        };
        let Some(count) = count else { return };
        let Some(size) = count.checked_mul(i64::from(unit)).filter(|&n| n > 0) else {
            self.diags
                .warning(span, "nonpositive or overflowing space allocation ignored");
            return;
        };
        if let Some(fill) = fill
            && self.eval_ref(fill).ok().and_then(|v| v.as_abs()) != Some(0)
        {
            self.diags
                .warning(span, "ignoring fill value in absolute section");
        }
        self.absolute_offset = self.absolute_offset.wrapping_add(size as u64);
    }

    pub(super) fn absolute_fill(&mut self, count: i64, size: i64, value: i64, span: Span) {
        if count < 0 || size < 0 {
            self.diags
                .warning(span, "negative repeat or size, `.fill` ignored");
            return;
        }
        if size > 8 {
            self.diags.warning(span, "`.fill` size clamped to 8");
        }
        if count != 0 && size != 0 && value != 0 {
            self.diags.error(
                span,
                "cannot fill the absolute section with a nonzero value",
            );
            return;
        }
        let bytes = (count as u64).wrapping_mul(size.min(8) as u64);
        self.absolute_offset = self.absolute_offset.wrapping_add(bytes);
    }

    pub(crate) fn absolute_align(&mut self, align: u64, max_skip: Option<u64>) {
        let padding = self.absolute_offset.wrapping_neg() & (align - 1);
        if max_skip.is_none_or(|max| max == 0 || padding <= max) {
            self.absolute_offset = self.absolute_offset.wrapping_add(padding);
        }
    }
}
