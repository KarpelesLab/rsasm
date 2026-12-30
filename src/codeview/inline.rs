//! Inline call sites, caller line attribution, and the binary annotations
//! following the fixed part of a CodeView S_INLINESITE record.

use super::{
    Assembler, Blob, Cursor, Loc, MAX_RECORD, Pos, SectionId, Span, State, SymbolId, TokKind,
};

#[derive(Clone, Copy)]
pub(super) struct Site {
    pub parent: u32,
    file: u32,
    line: u32,
    column: u16,
}

pub(super) struct Table {
    at: Pos,
    span: Span,
    id: u32,
    file: u32,
    line: u32,
    start: SymbolId,
    end: SymbolId,
}

impl State {
    /// View a row from one level of the call chain. For f -> g -> h,
    /// a row in h belongs to the g call site in f's line table, to the h
    /// call site in g's annotations and to h itself in h's annotations.
    fn attribute(&self, id: u32, index: usize) -> Option<Loc> {
        let (mut owner, mut loc) = self.locs[index];
        while owner != id {
            let site = self.funcs.get(&owner)?.site?;
            owner = site.parent;
            loc.file = site.file;
            loc.line = site.line;
            loc.column = site.column;
            loc.is_stmt = false;
        }
        Some(loc)
    }

    pub(super) fn line_rows(&self, id: u32) -> Vec<Loc> {
        let mut rows = Vec::new();
        let Some(f) = self.funcs.get(&id) else {
            return rows;
        };
        for i in f.extent.clone() {
            let Some(loc) = self.attribute(id, i) else {
                continue;
            };
            // Many instructions at one inline site produce one caller row.
            // Explicit rows of the caller are always preserved.
            if self.locs[i].0 != id
                && rows.last().is_some_and(|prev: &Loc| {
                    (prev.file, prev.line, prev.column) == (loc.file, loc.line, loc.column)
                })
            {
                continue;
            }
            rows.push(loc);
        }
        rows
    }
}

impl Assembler {
    /// `.cv_inline_site_id id within parent inlined_at file line [column]`.
    pub(super) fn cv_inline_site_id(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        let id = self.cv_func_number(cur, span)?;
        if self.coff.cv.funcs.contains_key(&id) {
            self.diags.error(span, "function id already allocated");
            return None;
        }
        self.cv_inline_keyword(cur, "within")?;
        let parent = self.cv_func_number(cur, span)?;
        // Requiring a previously allocated parent also rules out cycles.
        if !self.coff.cv.funcs.contains_key(&parent) {
            self.diags.error(
                span,
                "parent function id not introduced by `.cv_func_id` or `.cv_inline_site_id`",
            );
            return None;
        }
        self.cv_inline_keyword(cur, "inlined_at")?;
        let file = self.cv_inline_number(cur, "file number")?;
        if !self.coff.cv.files.contains_key(&file) {
            self.diags
                .error(span, "unassigned file number in `.cv_inline_site_id`");
            return None;
        }
        let line = self.cv_inline_number(cur, "line number")?;
        let column = if matches!(cur.peek().kind, TokKind::Int(_)) {
            self.cv_inline_number(cur, "column number")? as u16
        } else {
            0
        };
        self.coff.cv.funcs.entry(id).or_default().site = Some(Site {
            parent,
            file,
            line,
            column,
        });
        Some(())
    }

    fn cv_inline_keyword(&mut self, cur: &mut Cursor<'_>, word: &str) -> Option<()> {
        let tok = cur.peek();
        if tok.ident().is_none_or(|n| self.interner.get(n) != word) {
            self.diags.error(
                tok.span,
                format!("expected `{word}` in `.cv_inline_site_id`"),
            );
            return None;
        }
        cur.advance();
        Some(())
    }

    fn cv_inline_number(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<u32> {
        let span = cur.peek().span;
        let n = self.cv_int(cur, what)?;
        u32::try_from(n)
            .map_err(|_| {
                self.diags
                    .error(span, format!("CodeView {what} out of range"));
            })
            .ok()
    }

    /// `.cv_inline_linetable id file line start end`. The starting source
    /// position is the inlinee's definition, and the code interval is the
    /// entire containing function. Both can be declared later in the file.
    pub(super) fn cv_inline_linetable(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        let id = self.cv_func_number(cur, span)?;
        let file = self.cv_inline_number(cur, "file number")?;
        let line = self.cv_inline_number(cur, "line number")?;
        let start = self.cv_symbol(cur)?;
        let end = self.cv_symbol(cur)?;
        let sec = self.cv_section(span)?;
        let at = self.push_blob(sec, Blob::new(self.target().endian()), span);
        self.coff.cv.inline_tables.push(Table {
            at,
            span,
            id,
            file,
            line,
            start,
            end,
        });
        Some(())
    }

    pub(super) fn emit_cv_inline_table(&mut self, table: Table) -> Option<()> {
        let (sec, from, to) = self.cv_extent(table.start, table.end, table.span)?;
        match self.cv_annotations(&table, sec, from, to) {
            Ok(bytes) => {
                let mut b = Blob::new(self.target().endian());
                b.bytes = bytes;
                self.replace_coff_blob(table.at, b, table.span);
            }
            Err(reason) => self.diags.error(table.span, reason),
        }
        Some(())
    }

    fn cv_annotations(
        &self,
        table: &Table,
        sec: SectionId,
        from: u64,
        to: u64,
    ) -> Result<Vec<u8>, &'static str> {
        let cv = &self.coff.cv;
        let id = table.id;
        let func = cv
            .funcs
            .get(&id)
            .ok_or("function id not introduced by `.cv_func_id` or `.cv_inline_site_id`")?;
        if !cv.files.contains_key(&table.file) {
            return Err("unassigned file number in `.cv_inline_linetable`");
        }
        let mut program = Annotations {
            file: table.file,
            line: table.line,
            address: from,
            active: false,
            bytes: Vec::new(),
        };
        for i in func.extent.clone() {
            let pos = cv.locs[i].1.pos;
            let row = cv.attribute(id, i);
            if pos.0 != sec {
                if row.is_none() {
                    continue;
                }
                return Err("inline locations must be in the containing function's section");
            }
            let address = self.pos_offset(pos);
            if !(program.address..=to).contains(&address) {
                return Err("inline location outside the containing function's code range");
            }
            match row {
                Some(loc) => program.advance(cv, address, loc)?,
                None => program.close(address)?,
            }
        }
        // Stop at the next caller or sibling row, or the function end
        // if the final instructions are all part of this inline site.
        let end = cv
            .locs
            .get(func.extent.end)
            .filter(|(_, loc)| loc.pos.0 == sec)
            .map_or(to, |(_, loc)| self.pos_offset(loc.pos).min(to));
        program.close(end)?;
        Ok(program.bytes)
    }
}

// BinaryAnnotationOpcode in Microsoft's cvinfo.h.
const CHANGE_CODE_OFFSET: u8 = 3;
const CHANGE_CODE_LENGTH: u8 = 4;
const CHANGE_FILE: u8 = 5;
const CHANGE_LINE_OFFSET: u8 = 6;
const CHANGE_CODE_OFFSET_AND_LINE_OFFSET: u8 = 11;

struct Annotations {
    file: u32,
    line: u32,
    address: u64,
    active: bool,
    bytes: Vec<u8>,
}

impl Annotations {
    /// CodeView encodes 7, 14 or 29 bits of operand, most significant
    /// byte first. Each opcode used here fits in a single byte.
    fn emit(&mut self, opcode: u8, operand: u64) -> Result<(), &'static str> {
        self.bytes.push(opcode);
        match operand {
            0..=0x7f => self.bytes.push(operand as u8),
            0x80..=0x3fff => self
                .bytes
                .extend_from_slice(&(0x8000 | operand as u16).to_be_bytes()),
            0x4000..=0x1fff_ffff => self
                .bytes
                .extend_from_slice(&(0xc000_0000 | operand as u32).to_be_bytes()),
            _ => return Err("CodeView inline annotation operand exceeds 29 bits"),
        }
        // The S_INLINESITE fixed header occupies 16 bytes of the record.
        if self.bytes.len() > MAX_RECORD - 16 {
            return Err("CodeView inline annotations exceed the maximum symbol record length");
        }
        Ok(())
    }

    fn advance(&mut self, cv: &State, address: u64, loc: Loc) -> Result<(), &'static str> {
        if self.active && self.file == loc.file && self.line == loc.line {
            return Ok(());
        }
        if self.file != loc.file {
            let offset = cv
                .checksums
                .filter(|&n| n >= loc.file)
                .and_then(|_| cv.checksum_offset(loc.file))
                .ok_or("a CodeView inline file change needs a matching `.cv_filechecksums`")?;
            self.emit(CHANGE_FILE, u64::from(offset))?;
        }
        let code_delta = address - self.address;
        let delta = i64::from(loc.line) - i64::from(self.line);
        // Bit zero is the sign, the remaining bits are the magnitude.
        let line_delta = delta.unsigned_abs() << 1 | u64::from(delta < 0);
        if code_delta < 16 && line_delta < 8 {
            self.emit(
                CHANGE_CODE_OFFSET_AND_LINE_OFFSET,
                line_delta << 4 | code_delta,
            )?;
        } else {
            if line_delta != 0 {
                self.emit(CHANGE_LINE_OFFSET, line_delta)?;
            }
            self.emit(CHANGE_CODE_OFFSET, code_delta)?;
        }
        self.file = loc.file;
        self.line = loc.line;
        self.address = address;
        self.active = true;
        Ok(())
    }

    fn close(&mut self, end: u64) -> Result<(), &'static str> {
        if self.active {
            let len = end
                .checked_sub(self.address)
                .ok_or("reversed CodeView inline code range")?;
            self.emit(CHANGE_CODE_LENGTH, len)?;
            self.active = false;
            self.address = end;
        }
        Ok(())
    }
}
