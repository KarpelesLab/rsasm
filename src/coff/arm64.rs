//! Windows ARM64 structured exception handling.
//!
//! A prologue's operations are read in reverse instruction order. Each
//! epilogue has its own start address and reads its operations forwards.
//! Keep the ranges as labels until layout has settled, then share equal
//! sequences and suffixes before computing the byte indices in .xdata.
//!
//! Reference: <https://learn.microsoft.com/cpp/build/arm64-exception-handling>.

mod opcode;
mod packed;

use super::{Proc, UNW_FLAG_EHANDLER};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::dwarf::emit::Blob;
use crate::expr::{BinOp, ExprKind};
use crate::reloc::RelocClass;
use crate::section::FixupKind;
use crate::source::Span;
use crate::symbol::SymbolId;
use opcode::Op;

// Both the function length and an epilogue's starting position are 18-bit
// counts of four-byte instructions. Larger functions need multiple records.
const MAX_WORDS: u32 = 0x3ffff;
const END: u8 = 0xe4;
const END_C: u8 = 0xe5;

#[derive(Default)]
pub(super) struct Frame {
    prologue: Vec<Op>,
    epilogues: Vec<Epilogue>,
    handler_data: bool,
}

struct Epilogue {
    begin: SymbolId,
    end: Option<SymbolId>,
    ops: Vec<Op>,
    span: Span,
}

impl Frame {
    fn open_epilogue(&mut self) -> Option<&mut Epilogue> {
        self.epilogues.last_mut().filter(|e| e.end.is_none())
    }
}

impl Assembler {
    pub(super) fn arm64_seh_directive(&mut self, name: &str, cur: &mut Cursor<'_>, span: Span) {
        if name == ".seh_proc" {
            self.seh_proc(cur, span);
            return;
        }
        let Some(p) = self.coff.open.as_mut() else {
            self.diags
                .error(span, format!("`{name}` needs an open `.seh_proc` block"));
            return;
        };
        if name == ".seh_endproc" {
            self.arm64_endproc(span);
            return;
        }
        if p.arm64.handler_data {
            self.diags
                .error(span, "expected `.seh_endproc` after ARM64 handler data");
            return;
        }
        if name == ".seh_handler" {
            if p.handler.is_some() {
                self.diags.error(span, "duplicate `.seh_handler`");
                return;
            }
            self.seh_handler(cur, span);
            if self
                .coff
                .open
                .as_ref()
                .and_then(|p| p.handler)
                .is_some_and(|(_, flags)| flags == 0)
            {
                self.diags
                    .error(span, "`.seh_handler` expects `@except` or `@unwind`");
            }
            return;
        }
        if name == ".seh_handlerdata" {
            if p.arm64.open_epilogue().is_some() {
                self.diags
                    .error(span, "finish the ARM64 epilogue before `.seh_handlerdata`");
                return;
            }
            let text = p.section;
            if p.end.is_none() {
                if self.cur != text {
                    self.diags.error(
                        span,
                        "mark the function end in its code section with `.seh_endfunclet`",
                    );
                    return;
                }
                let end = self.anon_label(span);
                self.coff.open.as_mut().unwrap().end = Some(end);
            }
            let xdata = self.coff_unwind_section(".xdata", text);
            self.set_section(xdata);
            let at = self.arm64_reserve_info(xdata, span);
            let p = self.coff.open.as_mut().unwrap();
            p.info_at = Some(at);
            p.arm64.handler_data = true;
            return;
        }
        if self.cur != p.section || p.end.is_some() {
            self.diags
                .error(span, format!("`{name}` must be inside the function's code"));
            return;
        }
        match name {
            ".seh_endprologue" => {
                if p.prologue_end.is_some() {
                    self.diags.error(span, "duplicate `.seh_endprologue`");
                    return;
                }
                if !Op::normalize(&mut p.arm64.prologue) {
                    self.diags.error(
                        span,
                        "`.seh_save_next` needs a preceding register pair and another pair to save",
                    );
                }
                let at = self.anon_label(span);
                self.coff.open.as_mut().unwrap().prologue_end = Some(at);
            }
            ".seh_startepilogue" => {
                if p.prologue_end.is_none() || p.arm64.open_epilogue().is_some() {
                    self.diags
                        .error(span, "expected a complete prologue and no open epilogue");
                    return;
                }
                let begin = self.anon_label(span);
                self.coff
                    .open
                    .as_mut()
                    .unwrap()
                    .arm64
                    .epilogues
                    .push(Epilogue {
                        begin,
                        end: None,
                        ops: Vec::new(),
                        span,
                    });
            }
            ".seh_endepilogue" => {
                let end = self.anon_label(span);
                let Some(e) = self.coff.open.as_mut().unwrap().arm64.open_epilogue() else {
                    self.diags
                        .error(span, "`.seh_endepilogue` without `.seh_startepilogue`");
                    return;
                };
                e.end = Some(end);
                // Use save order for both sequences. Encoding walks backwards.
                e.ops.reverse();
                if !Op::normalize(&mut e.ops) {
                    self.diags.error(
                        span,
                        "`.seh_save_next` needs a matching register pair in this epilogue",
                    );
                }
            }
            ".seh_endfunclet" => {
                if p.arm64.open_epilogue().is_some() {
                    self.diags
                        .error(span, "expected `.seh_endepilogue` before `.seh_endfunclet`");
                    return;
                }
                let end = self.anon_label(span);
                self.coff.open.as_mut().unwrap().end = Some(end);
            }
            _ => {
                let Some(op) = self.arm64_unwind_op(name, cur, span) else {
                    return;
                };
                let p = self.coff.open.as_mut().unwrap();
                if let Some(e) = p.arm64.open_epilogue() {
                    e.ops.push(op);
                } else if p.prologue_end.is_none() {
                    p.arm64.prologue.push(op);
                } else {
                    self.diags.error(
                        span,
                        format!("`{name}` must be in an ARM64 prologue or epilogue"),
                    );
                }
            }
        }
    }

    /// Preserve source order even when another function's handler data is
    /// written before the first function's record has a known size.
    fn arm64_reserve_info(&mut self, xdata: crate::section::SectionId, span: Span) -> u32 {
        self.push_unwind_align(xdata, span);
        self.push_blob(xdata, Blob::new(self.target().endian()), span)
            .1
    }

    fn arm64_endproc(&mut self, span: Span) {
        let mut p = self.coff.open.take().unwrap();
        if let Some(e) = p.arm64.open_epilogue() {
            self.diags.error(
                e.span,
                "unterminated ARM64 epilogue, expected `.seh_endepilogue`",
            );
            return;
        }
        if p.end.is_none() {
            if self.cur != p.section {
                self.diags
                    .error(span, "the ARM64 function must end in its code section");
                return;
            }
            p.end = Some(self.anon_label(span));
        }
        let xdata = self.coff_unwind_section(".xdata", p.section);
        if p.prologue_end.is_none() {
            // Leaf functions can omit the unwind record altogether.
            if !p.arm64.prologue.is_empty() || p.info_at.is_some() || p.handler.is_some() {
                self.diags
                    .error(span, "this ARM64 function has no `.seh_endprologue`");
            }
            return;
        }
        if p.info_at.is_none() {
            p.info_at = Some(self.arm64_reserve_info(xdata, span));
        }
        self.coff.procs.push(p);
    }

    pub(super) fn emit_arm64_unwind(&mut self, procs: Vec<Proc>) {
        for p in procs {
            if let Err((span, msg)) = self.arm64_function(&p) {
                self.diags.error(span, msg);
            }
        }
    }

    fn arm64_function(&mut self, p: &Proc) -> Result<(), (Span, String)> {
        let span = p.span;
        let base = self.symbol_addr(p.begin).unwrap_or(0);
        let offset = |id| {
            let n = self.symbol_addr(id).unwrap_or(0) - base;
            if base % 4 != 0 || n % 4 != 0 || !(0..=u32::MAX as i64).contains(&n) {
                return Err((
                    span,
                    "ARM64 unwind ranges must be aligned to four-byte instructions".to_owned(),
                ));
            }
            Ok(n as u32 / 4)
        };
        let size = offset(p.end.unwrap())?;
        let prologue = offset(p.prologue_end.unwrap())?;
        check_size(span, "prologue", prologue, &p.arm64.prologue)?;
        let mut epilogues = Vec::new();
        for e in &p.arm64.epilogues {
            let start = offset(e.begin)?;
            let end = offset(e.end.unwrap())?;
            check_size(e.span, "epilogue", end - start, &e.ops)?;
            epilogues.push(Scope {
                start,
                end,
                ops: &e.ops,
            });
        }
        let info_at = (
            self.coff_unwind_section(".xdata", p.section),
            p.info_at.unwrap(),
        );
        let pdata = self.coff_unwind_section(".pdata", p.section);
        let mut info = Blob::new(self.target().endian());
        let mut table = Blob::new(self.target().endian());
        let image_relative = FixupKind::data(4)
            .with_reloc(self.target().data_reloc(4, false).unwrap_or(0))
            .with_class(RelocClass::ImageRelative)
            .linker_only();
        let handler = p
            .handler
            .filter(|(_, f)| f & UNW_FLAG_EHANDLER != 0)
            .map(|(e, _)| e);
        let begin = self.exprs.alloc(ExprKind::SymId(p.begin), span);
        if handler.is_none()
            && !p.arm64.handler_data
            && let Some(word) = packed::word(size, &p.arm64.prologue, &epilogues)
        {
            table.fixup(4, begin, image_relative);
            table.int(u64::from(word), 4);
            self.push_blob(pdata, table, span);
            return Ok(());
        }
        let mut start = 0;
        let mut rest = epilogues.as_slice();
        loop {
            // Move a boundary back to the epilogue's start if otherwise it
            // would separate a restore from the return it belongs to.
            let mut end = size.min(start + MAX_WORDS);
            let mut count = rest.partition_point(|e| e.start < end);
            if end < size && count != 0 && rest[count - 1].end >= end {
                end = rest[count - 1].start;
                count -= 1;
            }
            if (end == start && size != 0) || (start == 0 && prologue > end) {
                return Err((
                    span,
                    "ARM64 unwind range too large to split at an instruction boundary".into(),
                ));
            }
            let address = if start == 0 {
                begin
            } else {
                let n = self.exprs.int(u64::from(start) * 4, span);
                self.exprs
                    .alloc(ExprKind::Binary(BinOp::Add, begin, n), span)
            };
            table.fixup(4, address, image_relative);
            let location = self.pos_expr(info_at, info.len());
            table.fixup(4, location, image_relative);
            write_record(
                &mut info,
                start,
                end,
                &p.arm64.prologue,
                &rest[..count],
                handler.is_some(),
            )
            .map_err(|msg| (span, msg.to_owned()))?;
            if let Some(e) = handler {
                info.fixup(4, e, image_relative);
            }
            if end == size {
                break;
            }
            start = end;
            rest = &rest[count..];
        }
        self.replace_coff_blob(info_at, info, span);
        self.push_blob(pdata, table, span);
        Ok(())
    }
}

fn check_size(span: Span, which: &str, words: u32, ops: &[Op]) -> Result<(), (Span, String)> {
    // The special frame opcodes restore an entire machine context, which
    // has no one-to-one relationship with instructions in this function.
    if words as usize != ops.len() && !ops.iter().any(|op| matches!(op, Op::Special(_))) {
        return Err((
            span,
            format!(
                "ARM64 {which} contains {words} instruction{} and {} unwind operation{}",
                if words == 1 { "" } else { "s" },
                ops.len(),
                if ops.len() == 1 { "" } else { "s" }
            ),
        ));
    }
    Ok(())
}

struct Scope<'a> {
    start: u32,
    end: u32,
    /// In save order, just like the prologue.
    ops: &'a [Op],
}

/// Return the byte index of a sequence in the code pool. The end opcode
/// corresponds to the final return or tail branch in an epilogue.
fn append_codes(bytes: &mut Vec<u8>, ops: &[Op]) -> usize {
    let offset = bytes.len();
    for op in ops.iter().rev() {
        op.encode(bytes);
    }
    bytes.push(END);
    offset
}

fn write_record(
    info: &mut Blob,
    start: u32,
    end: u32,
    prologue: &[Op],
    epilogues: &[Scope<'_>],
    handler: bool,
) -> Result<(), &'static str> {
    let mut codes = Vec::new();
    if start != 0 {
        // Continuations have no prologue. END_C chains to the real one.
        codes.push(END_C);
    }
    append_codes(&mut codes, prologue);
    let prologue_end = codes.len();
    let mut scopes = Vec::new();
    let mut seen = std::collections::HashMap::new();
    for e in epilogues {
        let index = *seen.entry(e.ops).or_insert_with(|| {
            if prologue.starts_with(e.ops) {
                // A prefix in save order is a suffix in unwind order.
                let mut suffix = Vec::new();
                append_codes(&mut suffix, e.ops);
                prologue_end - suffix.len()
            } else {
                append_codes(&mut codes, e.ops)
            }
        });
        scopes.push((e.start - start, index));
    }
    let words = codes.len().div_ceil(4);
    if words > 255 {
        return Err("ARM64 unwind codes exceed 255 words");
    }
    let single = match epilogues {
        [e] if e.end + 1 == end && scopes[0].1 <= 31 && words <= 31 => Some(scopes[0].1),
        [] if start != 0 => Some(0),
        _ => None,
    };
    let count = single.unwrap_or(scopes.len());
    if count > 65535 {
        return Err("too many ARM64 epilogue scopes in one record");
    }
    let mut header =
        (end - start) | (u32::from(handler) << 20) | (u32::from(single.is_some()) << 21);
    if words <= 31 && count <= 31 {
        header |= (count as u32) << 22 | (words as u32) << 27;
        info.int(u64::from(header), 4);
    } else {
        info.int(u64::from(header), 4);
        info.int(count as u64 | (words as u64) << 16, 4);
    }
    if single.is_none() {
        for (offset, index) in scopes {
            info.int(u64::from(offset) | (index as u64) << 22, 4);
        }
    }
    codes.resize(words * 4, 0xe3);
    info.bytes.extend_from_slice(&codes);
    Ok(())
}
