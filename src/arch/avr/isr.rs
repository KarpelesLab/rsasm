//! GCC emits one `__gcc_isr 1`, zero or more `__gcc_isr 2` and a final
//! `__gcc_isr 0, reg`. Only the last marker tells us the extra register and
//! the full set of clobbers. Keep entry and exit as variable-size fragments
//! until then, so labels and branches can refer to either side of them.
//!
//! The scan and the save order follow GNU as 2.47's AVR contract, including
//! the flag-preserving LDI/MOV optimization for PR32704.

use super::insn::Insn;
use super::isa::Mcu;
use super::operand::{self, Operand};
use crate::arch::{AsmCtx, InsnRequest, Request};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::ExprKind;
use crate::section::{FragKind, SectionId, Variant};
use crate::source::Span;

pub(super) struct Block {
    pub start: Span,
    section: SectionId,
    entry: u32,
    exits: Vec<u32>,
    expr_start: usize,
    tmp: u16,
    need_tmp: bool,
    need_zero: bool,
    need_status: bool,
}

impl Block {
    pub fn observe(&mut self, form: &Insn, registers: u32) {
        // Any reference counts, including reading a register. Instructions
        // touching the interrupt enable bit alone are covered by RETI.
        self.need_status |= !matches!(
            form.name,
            "ldi"
                | "swap"
                | "mov"
                | "movw"
                | "sei"
                | "cli"
                | "reti"
                | "brie"
                | "brid"
                | "nop"
                | "wdr"
                | "sleep"
                | "ld"
                | "ldd"
                | "lds"
                | "pop"
                | "in"
                | "lpm"
                | "elpm"
                | "st"
                | "std"
                | "sts"
                | "push"
                | "out"
                | "rjmp"
                | "jmp"
                | "ijmp"
                | "ret"
                | "sbrc"
                | "sbrs"
                | "sbic"
                | "sbis"
                | "cpse"
                | "sbi"
                | "cbi"
                | "lac"
                | "las"
                | "lat"
                | "xch"
        );
        let uses_tmp = registers & (1 << self.tmp) != 0;
        let pair = form.name.contains("call")
            || form.name.contains("mul")
            || form.name == "des"
            || (form.name == "movw" && uses_tmp);
        self.need_tmp |= uses_tmp || pair || (form.name.ends_with("lpm") && form.ops == "?");
        self.need_zero |= registers & (2 << self.tmp) != 0 || pair;
    }

    fn expand(self, cx: &mut AsmCtx<'_>, reg: u16) {
        let tmp = self.tmp;
        let zero = tmp + 1;
        // CLR r1 affects flags. If we have a high register available we can
        // initialize r1 without saving SREG. The reduced core has LDI r17.
        let clear = tmp == 0 && self.need_zero && !self.need_status;
        let use_mov = clear && reg >= 16;
        let status = self.need_status || (clear && !use_mov);
        let work = if use_mov {
            Some(reg)
        } else if self.need_tmp {
            Some(tmp)
        } else if self.need_zero {
            Some(zero)
        } else if status || reg > zero {
            Some(reg)
        } else {
            None
        };

        let mut frame = Frame::default();
        if let Some(work) = work {
            frame.push(work, false);
            if status {
                frame.push(work, true);
            }
            if self.need_zero {
                frame.push(zero, false);
                if use_mov {
                    frame.emit(0xe000 | ((work & 15) << 4)); // LDI work, 0
                    frame.emit(0x2e10 | (work & 15)); // MOV r1, work
                } else if tmp == 0 {
                    frame.emit(0x2411); // CLR r1
                } else {
                    frame.emit(0xe010); // LDI r17, 0
                }
            }
            if self.need_tmp {
                frame.push(tmp, false);
            }
            if reg > zero {
                frame.push(reg, false);
            }
        }

        // Only the expressions in this handler see this particular count.
        // This covers both direct operands and GCC's stack-size assignments.
        for expr in &mut cx.exprs.nodes[self.expr_start..] {
            if let ExprKind::Sym(name) = expr.kind
                && cx.interner.get(name) == "__gcc_isr.n_pushed"
            {
                expr.kind = ExprKind::Int(frame.slots.len() as u64);
            }
        }

        let mut epilogue = Vec::new();
        for &(r, status) in frame.slots.iter().rev() {
            epilogue.extend((0x900f | (r << 4)).to_le_bytes()); // POP
            if status {
                epilogue.extend((0xbe0f | (r << 4)).to_le_bytes()); // OUT SREG, r
            }
        }
        cx.requests.push(Request::AvrIsr(Expansion {
            section: self.section,
            entry: self.entry,
            exits: self.exits,
            prologue: frame.prologue,
            epilogue,
        }));
    }
}

#[derive(Default)]
struct Frame {
    prologue: Vec<u8>,
    slots: Vec<(u16, bool)>,
}

impl Frame {
    fn emit(&mut self, word: u16) {
        self.prologue.extend(word.to_le_bytes());
    }

    fn push(&mut self, r: u16, status: bool) {
        // A working register may serve several purposes but needs saving
        // only once. SREG has its own stack slot.
        if self.slots.contains(&(r, status)) {
            return;
        }
        self.slots.push((r, status));
        if status {
            self.emit(0xb60f | (r << 4)); // IN r, SREG
        }
        self.emit(0x920f | (r << 4)); // PUSH
    }
}

#[derive(Clone, Debug)]
pub struct Expansion {
    section: SectionId,
    entry: u32,
    exits: Vec<u32>,
    prologue: Vec<u8>,
    epilogue: Vec<u8>,
}

impl Expansion {
    pub(crate) fn apply(self, asm: &mut Assembler) {
        let section = asm.section_mut(self.section);
        for (idx, bytes) in std::iter::once((self.entry, &self.prologue))
            .chain(self.exits.into_iter().map(|idx| (idx, &self.epilogue)))
        {
            // An earlier diagnostic may have prevented fragment emission.
            if let Some(frag) = section.frags.get_mut(idx as usize)
                && frag.relaxable
                && let FragKind::Bytes { variants, .. } = &mut frag.kind
            {
                variants[0].bytes.clone_from(bytes);
                frag.relaxable = false;
            }
        }
    }
}

pub(super) fn marker(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    mcu: Mcu,
    handler: &mut Option<Block>,
) -> Option<Vec<Variant>> {
    if cx.state.features & super::option::GCC_ISR == 0 {
        cx.error(req.span, "`__gcc_isr` requires `-mgcc-isr`");
        return None;
    }
    let pieces = Cursor::new(req.operands).split_commas();
    let Some(first) = pieces.first() else {
        cx.error(
            req.span,
            "expected `__gcc_isr 1`, `__gcc_isr 2` or `__gcc_isr 0, reg`",
        );
        return None;
    };
    let chunk = operand::constant(cx, Operand::new(first, req.span), "the interrupt marker", 2)?;
    if pieces.len() != if chunk == 0 { 2 } else { 1 } {
        cx.error(
            req.span,
            "expected `__gcc_isr 1`, `__gcc_isr 2` or `__gcc_isr 0, reg`",
        );
        return None;
    }
    let idx = cx.sections[cx.section.0 as usize].next_frag_index();
    if chunk == 1 {
        if handler.is_some() {
            cx.error(req.span, "nested `__gcc_isr 1`");
            return None;
        }
        *handler = Some(Block {
            start: req.span,
            section: cx.section,
            entry: idx,
            exits: Vec::new(),
            expr_start: cx.exprs.len(),
            tmp: if mcu.mach == 100 { 16 } else { 0 },
            need_tmp: false,
            need_zero: false,
            need_status: false,
        });
    } else {
        let Some(block) = handler else {
            cx.error(req.span, "expected `__gcc_isr 1` before this marker");
            return None;
        };
        if block.section != cx.section {
            cx.error(
                req.span,
                "all `__gcc_isr` markers must be in the same section",
            );
            return None;
        }
        if chunk == 2 {
            block.exits.push(idx);
        } else {
            let (reg, _) = operand::register(cx, Operand::new(pieces[1], req.span), b'r', mcu)?;
            handler.take()?.expand(cx, reg);
        }
    }
    cx.relaxable = chunk != 0;
    Some(vec![Variant::default()])
}
