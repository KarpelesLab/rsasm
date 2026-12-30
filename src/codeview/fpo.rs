//! Frame pointer omission data for Windows i386. A DEBUG_S_FRAMEDATA
//! subsection starts with the function's RVA. Each successive FrameData
//! record describes the remaining code and a postfix program that can
//! unwind the stack as it stands at that point in the prologue.

use super::{Assembler, Blob, Cursor, ExprKind, Pos, Punct, RelocClass, Span, SymbolId};
use crate::output::coff;
use std::collections::HashMap;
use std::fmt::Write;

const SUB_FRAMEDATA: u64 = 0xf5;
const IS_FUNCTION_START: u64 = 4;

#[derive(Default)]
pub(super) struct Frames {
    open: Option<Proc>,
    closed: HashMap<SymbolId, (Proc, Pos)>,
}

#[derive(Clone)]
struct Proc {
    span: Span,
    name: SymbolId,
    params: u32,
    start: Pos,
    prologue_end: Option<Pos>,
    steps: Vec<(Pos, Step)>,
}

#[derive(Clone, Copy)]
enum Step {
    Entry,
    Push(&'static str),
    SetFrame(&'static str),
    Alloc(u32),
    Align(u32),
}

impl Assembler {
    pub(super) fn cv_fpo(&mut self, name: &str, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        if coff::machine(self.target()) != Some(coff::MACHINE_I386) {
            self.diags.error(
                span,
                format!("`{name}` describes an i386 frame and requires i386 PE/COFF"),
            );
            return None;
        }
        match name {
            ".cv_fpo_proc" => {
                if self.coff.cv.fpo.open.is_some() {
                    self.diags.error(
                        span,
                        "opening a new `.cv_fpo_proc` before `.cv_fpo_endproc`",
                    );
                    return None;
                }
                let name = self.cv_symbol(cur)?;
                let params = self.cv_number(cur, "parameter byte count")?;
                self.cv_section(span)?;
                let start = self.dwarf_pos();
                self.coff.cv.fpo.open = Some(Proc {
                    span,
                    name,
                    params,
                    start,
                    prologue_end: None,
                    steps: vec![(start, Step::Entry)],
                });
                return Some(());
            }
            ".cv_fpo_data" => return self.cv_fpo_data(cur, span),
            _ => {}
        }

        let Some(frame) = &self.coff.cv.fpo.open else {
            self.diags.error(
                span,
                format!("`{name}` requires a preceding `.cv_fpo_proc`"),
            );
            return None;
        };
        if self.cur != frame.start.0 {
            self.diags.error(
                span,
                "i386 frame directives must be in the procedure's section",
            );
            return None;
        }
        if name == ".cv_fpo_endproc" {
            let frame = self.coff.cv.fpo.open.take()?;
            if frame.prologue_end.is_none() && frame.steps.len() > 1 {
                self.diags.error(span, "missing `.cv_fpo_endprologue`");
                return None;
            }
            let end = self.dwarf_pos();
            self.coff.cv.fpo.closed.insert(frame.name, (frame, end));
            return Some(());
        }
        if frame.prologue_end.is_some() {
            self.diags
                .error(span, format!("`{name}` must precede `.cv_fpo_endprologue`"));
            return None;
        }
        let step = match name {
            ".cv_fpo_endprologue" => {
                let pos = self.dwarf_pos();
                self.coff.cv.fpo.open.as_mut()?.prologue_end = Some(pos);
                return Some(());
            }
            ".cv_fpo_pushreg" => Step::Push(self.cv_fpo_register(cur)?),
            ".cv_fpo_setframe" => Step::SetFrame(self.cv_fpo_register(cur)?),
            ".cv_fpo_stackalloc" => Step::Alloc(self.cv_number(cur, "stack allocation")?),
            ".cv_fpo_stackalign" => {
                if !frame
                    .steps
                    .iter()
                    .any(|(_, step)| matches!(step, Step::SetFrame(_)))
                {
                    self.diags
                        .error(span, "set a frame register before aligning the stack");
                    return None;
                }
                let align = self.cv_number(cur, "stack alignment")?;
                if !align.is_power_of_two() {
                    self.diags
                        .error(span, "stack alignment must be a positive power of two");
                    return None;
                }
                Step::Align(align)
            }
            _ => {
                self.diags
                    .error(span, format!("unknown i386 frame directive `{name}`"));
                return None;
            }
        };
        let at = self.dwarf_pos();
        self.coff.cv.fpo.open.as_mut()?.steps.push((at, step));
        Some(())
    }

    pub(super) fn finish_cv_fpo(&mut self) {
        if let Some(frame) = self.coff.cv.fpo.open.take() {
            self.diags
                .error(frame.span, "missing `.cv_fpo_endproc` after `.cv_fpo_proc`");
        }
    }

    fn cv_fpo_register(&mut self, cur: &mut Cursor<'_>) -> Option<&'static str> {
        cur.eat_punct(Punct::Percent);
        let tok = cur.advance();
        const REGS: [&str; 9] = [
            "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "eip",
        ];
        if let Some(n) = tok.ident()
            && let Some(name) = REGS
                .into_iter()
                .find(|&r| r.eq_ignore_ascii_case(self.interner.get(n)))
        {
            return Some(name);
        }
        self.diags
            .error(tok.span, "expected a 32-bit i386 frame register");
        None
    }

    /// Only `.cv_fpo_data` enters frame programs in the shared string table.
    /// Keep the procedure for a repeated directive, as for `.cv_linetable`.
    fn cv_fpo_data(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<()> {
        let name = self.cv_symbol(cur)?;
        let sec = self.cv_section(span)?;
        let Some((frame, end)) = self.coff.cv.fpo.closed.get(&name).cloned() else {
            self.diags.error(
                span,
                format!("no completed FPO data for `{}`", self.display_name(name)),
            );
            return None;
        };
        let mut b = Blob::new(self.target().endian());
        b.int(SUB_FRAMEDATA, 4);
        b.int(0, 4);
        let symbol = self.exprs.alloc(ExprKind::SymId(name), span);
        let kind = self
            .abs_kind(4)
            .with_class(RelocClass::ImageRelative)
            .linker_only();
        b.fixup(4, symbol, kind);

        let prologue = frame.prologue_end.unwrap_or(frame.start);
        let mut stack = Stack::default();
        for (at, step) in frame.steps {
            match stack.apply(step) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(reason) => {
                    self.diags.error(frame.span, reason);
                    return None;
                }
            }
            let recipe = self.coff.cv.string(stack.program().as_bytes());
            let offset = self.difference_expr((frame.start, 0), (at, 0));
            let code_size = self.difference_expr((at, 0), (end, 0));
            let prologue_size = self.difference_expr((at, 0), (prologue, 0));
            let flags = if matches!(step, Step::Entry) {
                IS_FUNCTION_START
            } else {
                0
            };
            b.fixup(4, offset, self.abs_kind(4));
            b.fixup(4, code_size, self.abs_kind(4));
            b.int(u64::from(stack.locals), 4);
            b.int(u64::from(frame.params), 4);
            b.int(0, 4); // MaxStackSize
            b.int(u64::from(recipe), 4);
            b.fixup(2, prologue_size, self.abs_kind(2));
            b.int(4 * stack.saved.len() as u64, 2);
            b.int(flags, 4);
        }
        b.patch(4, b.len() - 8, 4);
        self.push_blob(sec, b, span);
        Some(())
    }
}

/// Stack positions count down from the return address. Setting the frame
/// pointer and aligning ESP each capture the depth at that instruction.
#[derive(Default)]
struct Stack {
    depth: u32,
    locals: u32,
    saved: Vec<(&'static str, u32)>,
    frame: Option<(&'static str, u32)>,
    alignment: Option<(u32, u32)>,
}

impl Stack {
    /// A stack allocation with an established frame pointer leaves the
    /// current unwind program valid, so it needs no new FrameData record.
    fn apply(&mut self, step: Step) -> Result<bool, &'static str> {
        const TOO_DEEP: &str = "i386 frame size exceeds 32 bits";
        match step {
            Step::Entry => {}
            Step::Push(reg) => {
                if self.saved.len() == usize::from(u16::MAX / 4) {
                    return Err("i386 saved register size exceeds 16 bits");
                }
                self.depth = self.depth.checked_add(4).ok_or(TOO_DEEP)?;
                self.saved.push((reg, self.depth));
            }
            Step::SetFrame(reg) => self.frame = Some((reg, self.depth)),
            Step::Align(bytes) => self.alignment = Some((bytes, self.depth)),
            Step::Alloc(bytes) => {
                self.depth = self.depth.checked_add(bytes).ok_or(TOO_DEEP)?;
                self.locals += bytes;
                return Ok(self.frame.is_none());
            }
        }
        Ok(true)
    }

    /// The debugger evaluates this postfix program to recover the caller.
    /// With a realigned stack, T1 addresses the return slot and T0 the
    /// aligned base. Otherwise T0 alone addresses the return slot.
    fn program(&self) -> String {
        let base = if self.alignment.is_some() {
            "$T1"
        } else {
            "$T0"
        };
        let mut s = match self.frame {
            Some((reg, offset)) => format!("{base} ${reg} {offset} + = "),
            None => format!("{base} .raSearch = "),
        };
        if let Some((align, depth)) = self.alignment {
            write!(s, "$T0 $T1 {depth} - {align} @ = ").unwrap();
        }
        write!(s, "$eip {base} ^ = $esp {base} 4 + = ").unwrap();
        for (reg, offset) in &self.saved {
            write!(s, "${reg} {base} {offset} - ^ = ").unwrap();
        }
        s
    }
}
