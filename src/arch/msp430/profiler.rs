//! GNU MSP430 profiling records. See the GNU as manual's "MSP 430 Profiling
//! Capability" and the `.profiler` section emitted by binutils 2.47.

use crate::arch::{AsmCtx, Request};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::{ExprKind, ExprRef};
use crate::lexer::{Punct, TokKind};
use crate::section::{SectionFlags, SectionKind};
use crate::source::Span;

// Bit positions in the first word, from entry (bit 0) to extra (bit 14).
const FLAGS: &[u8] = b"sxiflcdIPpEejat";
const ENTRY_EXIT: u16 = 0x0003;
const INIT_FINI: u16 = 0x000c;
const PROLOGUE_EPILOGUE: u16 = 0x0f00;

pub(super) fn parse(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) {
    let tok = cur.advance();
    let bytes = match tok.kind {
        TokKind::Ident(name) => cx.interner.get(name).as_bytes(),
        TokKind::Str(index) => cx.pool.get(index),
        _ => {
            cx.error(tok.span, "expected profiling flags");
            return;
        }
    };
    let mut flags = 0u16;
    for flag in bytes {
        if let Some(bit) = FLAGS.iter().position(|b| b == flag) {
            flags |= 1 << bit;
        } else {
            cx.diags
                .warning(tok.span, "ignoring unknown profiling flag");
        }
    }
    if [ENTRY_EXIT, INIT_FINI, PROLOGUE_EPILOGUE]
        .iter()
        .any(|mask| (flags & mask).count_ones() > 1)
    {
        cx.error(tok.span, "ambiguous combination of profiling flags");
        cur.set_pos(cur.all().len());
        return;
    }
    let mut fields = [None; 3];
    for field in &mut fields {
        if cur.eat_punct(Punct::Comma).is_none() {
            break;
        }
        let Some(e) = cx.expr_parser().parse(cur) else {
            return;
        };
        *field = Some(e);
    }
    if fields[0].is_none() {
        cx.error(
            tok.span,
            "`.profiler` needs a function address after the flags",
        );
    } else if !cur.at_end() {
        cx.error(
            cur.remaining_span(),
            "unexpected operand after profiling record",
        );
        cur.set_pos(cur.all().len());
    } else {
        cx.requests.push(Request::Msp430Profile { flags, fields });
    }
}

impl Assembler {
    /// The second word points into the calling section. The function, cycle
    /// correction and extra value are ordinary `.word` items in the profile section,
    /// where `.` means the current field. Preserve `.previous` and the
    /// section stack while appending the record.
    pub(crate) fn msp430_profile(&mut self, flags: u16, fields: [Option<ExprRef>; 3], span: Span) {
        if !self.options.relocatable {
            return;
        }
        let name = self.interner.intern(".profiler");
        let id =
            self.get_or_create_section(name, SectionKind::Progbits, SectionFlags::default(), 1);
        if self.section(id).kind != SectionKind::Progbits || self.section(id).flags.alloc {
            self.diags
                .error(span, "incompatible existing `.profiler` section");
            return;
        }
        let at = self.anon_label(span);
        if self.section(self.cur).flags.exec {
            self.symbols.get_mut(at).target_flags |= super::LABEL_IN_CODE;
        }
        let address = self.exprs.alloc(ExprKind::SymId(at), span);
        let previous = std::mem::replace(&mut self.cur, id);
        self.cur_section().emit_bytes(&flags.to_le_bytes(), span);
        self.emit_value(2, address, span);
        for field in fields {
            if let Some(value) = field {
                self.emit_value(2, value, self.exprs.span(value));
            } else {
                self.cur_section().emit_bytes(&[0, 0], span);
            }
        }
        self.cur = previous;
    }
}
