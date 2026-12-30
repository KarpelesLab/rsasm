//! CodeView S_DEFRANGE_* records for a local variable or part of it.
//!
//! The ranges for one location are written together, with gaps recording
//! the time spent elsewhere. These are symbol records in a stream whose
//! S_LOCAL, subsection header and lengths are supplied by the compiler.

use super::{Assembler, Blob, Cursor, Pos, Punct, Span, SymbolId};

const S_DEFRANGE_REGISTER: u64 = 0x1141;
const S_DEFRANGE_FRAMEPOINTER_REL: u64 = 0x1142;
const S_DEFRANGE_SUBFIELD_REGISTER: u64 = 0x1143;
const S_DEFRANGE_REGISTER_REL: u64 = 0x1145;

/// CodeView's MaxDefRange and MaxRecordLength. The latter also limits
/// the gap count even if all the ranges together span very little code.
const MAX_RANGE: u64 = 0xf000;
const MAX_RECORD: usize = 0xff00;

pub(super) struct DefRange {
    at: Pos,
    span: Span,
    labels: Vec<(SymbolId, SymbolId)>,
    /// Kind and location operands, common to every record of this range.
    header: Vec<u8>,
}

impl Assembler {
    /// `.cv_def_range start end [start end ...], kind, operands`.
    pub(super) fn cv_def_range(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        let mut labels = Vec::new();
        loop {
            labels.push((self.cv_symbol(cur)?, self.cv_symbol(cur)?));
            if cur.eat_punct(Punct::Comma).is_some() {
                break;
            }
            if cur.at_end() {
                self.diags
                    .error(span, "expected a comma and a location for `.cv_def_range`");
                return None;
            }
        }
        let (kind, here) = self.expect_name(cur)?;
        let mut header = Blob::new(self.target().endian());
        match self.interner.get(kind) {
            "frame_ptr_rel" => {
                header.int(S_DEFRANGE_FRAMEPOINTER_REL, 2);
                let offset: i32 = self.cv_range_operand(cur, "frame pointer offset")?;
                header.int(offset as u64, 4);
            }
            "reg" | "subfield_reg" | "reg_rel" => {
                let record = match self.interner.get(kind) {
                    "reg" => S_DEFRANGE_REGISTER,
                    "subfield_reg" => S_DEFRANGE_SUBFIELD_REGISTER,
                    _ => S_DEFRANGE_REGISTER_REL,
                };
                header.int(record, 2);
                let reg: u16 = self.cv_range_operand(cur, "register number")?;
                header.int(u64::from(reg), 2);
                if record == S_DEFRANGE_REGISTER_REL {
                    let flags: u16 = self.cv_range_operand(cur, "register-relative flags")?;
                    let offset: i32 = self.cv_range_operand(cur, "base pointer offset")?;
                    header.int(u64::from(flags), 2);
                    header.int(offset as u64, 4);
                } else {
                    header.int(0, 2); // MayHaveNoName
                    if record == S_DEFRANGE_SUBFIELD_REGISTER {
                        let offset: u32 = self.cv_range_operand(cur, "offset in parent")?;
                        header.int(u64::from(offset), 4);
                    }
                }
            }
            _ => {
                self.diags
                    .error(here, "unknown location in `.cv_def_range`");
                return None;
            }
        }
        let sec = self.cv_section(span)?;
        let at = self.push_blob(sec, Blob::new(self.target().endian()), span);
        self.coff.cv.ranges.push(DefRange {
            at,
            span,
            labels,
            header: header.bytes,
        });
        Some(())
    }

    fn cv_range_operand<T: TryFrom<i64>>(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<T> {
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags
                .error(cur.peek().span, format!("expected a comma before {what}"));
            return None;
        }
        let e = self.parse_expr(cur)?;
        let n = self.eval_absolute(e, what)?;
        T::try_from(n)
            .map_err(|_| {
                self.diags.error(
                    self.exprs.span(e),
                    format!("{what} out of range in `.cv_def_range`"),
                );
            })
            .ok()
    }

    pub(super) fn emit_cv_def_range(&mut self, range: DefRange) -> Option<()> {
        let DefRange {
            at,
            span,
            labels,
            header,
        } = range;
        let mut runs = Vec::with_capacity(labels.len());
        let mut section = None;
        let mut previous_end = 0;
        for (start, end) in labels {
            let (sec, from, to) = self.cv_extent(start, end, span)?;
            if section.is_some_and(|s| s != sec) || from < previous_end {
                self.diags.error(
                    span,
                    "`.cv_def_range` requires ordered, non-overlapping ranges in the same section",
                );
                return None;
            }
            section = Some(sec);
            previous_end = to;
            runs.push((start, from, to));
        }

        let mut b = Blob::new(self.target().endian());
        // Length prefix, location, start offset, section index and extent.
        let base_len = 2 + header.len() + 8;
        let max_gaps = (MAX_RECORD - base_len) / 4;
        let mut rest = runs.as_slice();
        while let Some(&(symbol, start, mut end)) = rest.first() {
            let mut count = 1;
            while count <= max_gaps && count < rest.len() && rest[count].2 - start <= MAX_RANGE {
                end = rest[count].2;
                count += 1;
            }
            let (group, remaining) = rest.split_at(count);
            rest = remaining;
            // A single long run spans several records. Each has a fresh
            // relocation pair against the original start, plus its addend.
            let mut addend = 0;
            loop {
                let length = (end - start - addend).min(MAX_RANGE);
                b.int((base_len - 2 + 4 * (count - 1)) as u64, 2);
                b.bytes.extend_from_slice(&header);
                self.cv_secrel(&mut b, symbol, addend, span);
                self.cv_secidx(&mut b, symbol, span);
                b.int(length, 2);
                for pair in group.windows(2) {
                    b.int(pair[0].2 - start, 2);
                    b.int(pair[1].1 - pair[0].2, 2);
                }
                addend += length;
                if addend == end - start {
                    break;
                }
            }
        }
        self.replace_coff_blob(at, b, span);
        Some(())
    }
}
