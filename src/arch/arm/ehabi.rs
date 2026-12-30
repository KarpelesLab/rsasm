//! Arm EHABI32, "The object producer interface" and "Frame unwinding
//! instructions". Each annotated function contributes an eight-byte index
//! entry in code order. Longer programs live in a separate handling table.
//! <https://github.com/ARM-software/abi-aa/blob/main/ehabi32/ehabi32.rst>

use super::operand::{OperandKind, Parser, VecKind};
use super::{reg, reloc};
use crate::arch::AsmCtx;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::ExprKind;
use crate::output::Format;
use crate::section::{FixupKind, SectionFlags, SectionId, SectionKind};
use crate::source::Span;
use crate::symbol::SymbolId;

const EXIDX: SectionKind = SectionKind::Elf(0x7000_0001);
const FINISH: u8 = 0xb0;

#[derive(Clone, Copy, Debug)]
pub enum Directive {
    Start,
    End,
    CantUnwind,
    Save(u16),
    VSave(u8, u8),
    Pad(i32),
    SetFp(u8, i32),
}

pub(super) fn parse(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> Option<Directive> {
    match name {
        ".fnstart" => return Some(Directive::Start),
        ".fnend" => return Some(Directive::End),
        ".cantunwind" => return Some(Directive::CantUnwind),
        _ => {}
    }
    let span = cur.remaining_span();
    let ops = Parser { cx, suffixes: &[] }.parse_list(cur, name)?;
    let offset = |arg: &super::Operand| {
        let n = i32::try_from(cx.constant(arg.imm()?)?).ok()?;
        (n % 4 == 0).then_some(n)
    };
    if !ops.iter().any(|op| op.writeback) {
        match (name, ops.as_slice()) {
            (".save", [list]) => {
                if let OperandKind::List { mask, user: false } = list.kind {
                    return Some(Directive::Save(mask));
                }
            }
            (".vsave", [list]) => {
                if let OperandKind::VecList {
                    kind: VecKind::D,
                    first,
                    count,
                    lane: None,
                    spaced: false,
                    all: false,
                    ..
                } = list.kind
                    && (1..=16).contains(&count)
                    && first + count <= 32
                {
                    return Some(Directive::VSave(first, count));
                }
            }
            (".pad", [n]) => {
                if let Some(bytes) = offset(n) {
                    return Some(Directive::Pad(bytes));
                }
            }
            (".setfp", [fp, sp, rest @ ..]) => {
                if let Some(r) = fp.reg()
                    && !matches!(r, reg::PC | reg::SP)
                    && sp.reg() == Some(reg::SP)
                    && let Some(n) = match rest {
                        [] => Some(0),
                        [arg] => offset(arg),
                        _ => None,
                    }
                {
                    return Some(Directive::SetFp(r, n));
                }
            }
            _ => {}
        }
    }
    let why = match name {
        ".pad" => "expected a constant multiple of four",
        ".setfp" => "expected a frame register, sp and an optional word-aligned offset",
        ".vsave" => "expected a contiguous list of up to 16 D registers",
        _ => "expected a core register list",
    };
    cx.error(span, format!("`{name}` {why}"));
    None
}

pub(crate) struct Frame {
    pub(crate) span: Span,
    section: SectionId,
    start: SymbolId,
    cant_unwind: bool,
    prologue: Vec<Directive>,
}

impl Assembler {
    pub(crate) fn arm_unwind(&mut self, op: Directive, span: Span) {
        if self.options.format != Format::Elf
            || !self.options.relocatable
            || self.target().elf_machine() != 40
        {
            self.diags
                .error(span, "ARM exception tables require ARM ELF output");
            return;
        }
        if matches!(op, Directive::Start) {
            if self.arm_frame.is_some() {
                self.diags.error(span, "nested `.fnstart` without `.fnend`");
                return;
            }
            self.arm_frame = Some(Frame {
                span,
                section: self.cur,
                start: self.anon_label(span),
                cant_unwind: false,
                prologue: Vec::new(),
            });
            return;
        }
        let Some(frame) = &mut self.arm_frame else {
            self.diags
                .error(span, "unwind directive outside `.fnstart`");
            return;
        };
        if frame.section != self.cur {
            self.diags.error(
                span,
                "unwind directive in a different section from `.fnstart`",
            );
            return;
        }
        match op {
            Directive::End => {
                let frame = self.arm_frame.take().unwrap();
                if let Err(msg) = self.emit_arm_unwind(&frame) {
                    self.diags.error(span, msg);
                }
            }
            Directive::CantUnwind => frame.cant_unwind = true,
            _ => frame.prologue.push(op),
        }
    }

    fn unwind_section(
        &mut self,
        code: SectionId,
        kind: SectionKind,
    ) -> Result<SectionId, &'static str> {
        let section = self.section(code);
        let (group, comdat) = (section.group, section.comdat);
        let suffix = match self.interner.get(section.name) {
            ".text" => "",
            s => s,
        };
        let prefix = if kind == EXIDX {
            ".ARM.exidx"
        } else {
            ".ARM.extab"
        };
        let name = self.interner.intern(&format!("{prefix}{suffix}"));
        let flags = SectionFlags {
            group: group.is_some(),
            ..SectionFlags::rodata()
        };
        let id = self.get_or_create_section_in_group(name, kind, flags, 4, group);
        let s = self.section_mut(id);
        if s.kind != kind || s.flags != flags || s.link_order.is_some_and(|other| other != code) {
            return Err("conflicting ARM exception table section");
        }
        s.align = s.align.max(4);
        s.comdat = comdat;
        if kind == EXIDX {
            s.link_order = Some(code);
        }
        Ok(id)
    }

    fn emit_arm_unwind(&mut self, frame: &Frame) -> Result<(), &'static str> {
        let span = frame.span;
        let idx = self.unwind_section(frame.section, EXIDX)?;
        let prel = FixupKind::pcrel(4, 0)
            .with_field(31, 1)
            .with_reloc(reloc::PREL31);
        let start = self.exprs.alloc(ExprKind::SymId(frame.start), span);
        if frame.cant_unwind {
            self.section_mut(idx).emit_fixup(4, start, prel, span);
            self.section_mut(idx).emit_bytes(&1u32.to_le_bytes(), span);
            return Ok(());
        }

        let ops = program(&frame.prologue)?;
        let long = ops.len() > 3;
        let personality = if long {
            "__aeabi_unwind_cpp_pr1"
        } else {
            "__aeabi_unwind_cpp_pr0"
        };
        let name = self.interner.intern(personality);
        let expr = self.exprs.alloc(ExprKind::Sym(name), span);
        self.section_mut(idx)
            .emit_fixup(0, expr, FixupKind::data(0).linker_only(), span);
        self.section_mut(idx).emit_fixup(4, start, prel, span);
        // EHABI orders instruction bytes from the most significant byte of
        // each word. Both ARM backends currently write little-endian words.
        let (target, mut data) = if long {
            let more = (ops.len() - 2).div_ceil(4);
            let ext = self.unwind_section(frame.section, SectionKind::Progbits)?;
            let previous = self.cur;
            self.cur = ext;
            let here = self.anon_label(span);
            self.cur = previous;
            let expr = self.exprs.alloc(ExprKind::SymId(here), span);
            self.section_mut(idx).emit_fixup(4, expr, prel, span);
            (ext, vec![0x81, more as u8])
        } else {
            (idx, vec![0x80])
        };
        data.extend(ops);
        data.resize(data.len().next_multiple_of(4), FINISH);
        if long {
            data.extend([0; 4]); // empty descriptor list
        }
        for word in data.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        self.section_mut(target).emit_bytes(&data, span);
        Ok(())
    }
}

// The long form has two bytes in the first word and an eight-bit word count.
const MAX_PROGRAM: usize = 2 + 4 * 255;
const TOO_LONG: &str = "ARM unwind program exceeds the compact model word count";

fn adjust(out: &mut Vec<u8>, mut bytes: i64) -> Result<(), &'static str> {
    if bytes >= 0x204 {
        out.push(0xb2);
        out.extend(crate::layout::uleb128(((bytes - 0x204) / 4) as u64));
        return Ok(());
    }
    while bytes != 0 {
        if out.len() >= MAX_PROGRAM {
            return Err(TOO_LONG);
        }
        let step = bytes.clamp(-256, 256);
        out.push(if step < 0 { 0x40 } else { 0 } | ((step.abs() / 4 - 1) as u8));
        bytes -= step;
    }
    Ok(())
}

fn pop_core(out: &mut Vec<u8>, mask: u16) {
    // At the lowest addresses are r0-r3, which use a separate opcode.
    if mask & 15 != 0 {
        out.extend([0xb1, (mask & 15) as u8]);
    }
    let high = mask >> 4;
    if high == 0 {
        return;
    }
    let lr = 1 << (reg::LR - 4);
    let regs = high & !lr;
    if regs != 0 && regs <= 255 && regs & (regs + 1) == 0 {
        let last = regs.count_ones() as u8 - 1;
        out.push(0xa0 | last | if high & lr != 0 { 8 } else { 0 });
    } else {
        out.extend((0x8000 | high).to_be_bytes());
    }
}

fn program(prologue: &[Directive]) -> Result<Vec<u8>, &'static str> {
    // Track the stack depth at each save. A frame pointer can be set
    // midway through the prologue, before another register bank is saved.
    let mut depth = 0i64;
    let mut fp = None;
    let mut saves = Vec::new();
    for &op in prologue {
        let bytes = match op {
            Directive::SetFp(reg, offset) => {
                fp = Some((reg, depth - i64::from(offset)));
                continue;
            }
            Directive::Pad(bytes) => {
                depth += i64::from(bytes);
                continue;
            }
            Directive::Save(mask) => 4 * i64::from(mask.count_ones()),
            Directive::VSave(_, count) => 8 * i64::from(count),
            _ => unreachable!(),
        };
        saves.push((op, depth, bytes));
        depth += bytes;
    }
    let mut out = Vec::new();
    if let Some((reg, at)) = fp {
        out.push(0x90 | reg);
        depth = at;
    }
    for (op, before, bytes) in saves.into_iter().rev() {
        adjust(&mut out, depth - (before + bytes))?;
        match op {
            Directive::Save(mask) => pop_core(&mut out, mask),
            Directive::VSave(8, n) if n <= 8 => out.push(0xd0 | (n - 1)),
            Directive::VSave(first, n) => {
                out.extend([if first < 16 { 0xc9 } else { 0xc8 }, first << 4 | (n - 1)]);
            }
            _ => unreachable!(),
        }
        depth = before;
    }
    adjust(&mut out, depth)?;
    if out.len() > MAX_PROGRAM {
        return Err(TOO_LONG);
    }
    Ok(out)
}
