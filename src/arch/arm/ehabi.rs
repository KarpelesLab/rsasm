//! Arm EHABI32, "The object producer interface" and "Frame unwinding
//! instructions". Each annotated function contributes an eight-byte index
//! entry in code order. Longer programs, custom personality references and
//! language-specific descriptors live in a separate handling table.
//! <https://github.com/ARM-software/abi-aa/blob/main/ehabi32/ehabi32.rst>

use super::operand::{OperandKind, Parser, VecKind};
use super::{reg, reloc};
use crate::arch::AsmCtx;
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::ExprKind;
use crate::intern::Name;
use crate::lexer::TokKind;
use crate::output::Format;
use crate::section::{FixupKind, FragKind, Fragment, SectionFlags, SectionId, SectionKind};
use crate::source::Span;
use crate::symbol::SymbolId;

const EXIDX: SectionKind = SectionKind::Elf(0x7000_0001);
const FINISH: u8 = 0xb0;

#[derive(Clone, Copy, Debug)]
pub enum Personality {
    CantUnwind,
    Compact(u8),
    Generic(Name),
}

#[derive(Clone, Copy, Debug)]
pub enum Directive {
    Start,
    End,
    Personality(Personality),
    HandlerData,
    Save(u16),
    VSave(u8, u8),
    Pad(i32),
    SetFp(u8, i32),
}

pub(super) fn parse(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> Option<Directive> {
    let span = cur.remaining_span();
    match name {
        ".fnstart" => return Some(Directive::Start),
        ".fnend" => return Some(Directive::End),
        ".handlerdata" => return Some(Directive::HandlerData),
        ".cantunwind" => return Some(Directive::Personality(Personality::CantUnwind)),
        ".personality" => {
            if let TokKind::Ident(symbol) = cur.peek().kind {
                cur.advance();
                return Some(Directive::Personality(Personality::Generic(symbol)));
            }
            cx.error(span, "`.personality` expects a routine name");
            return None;
        }
        ".personalityindex" => {
            let expr = cx.expr_parser().parse(cur)?;
            if let Some(index @ 0..=2) = cx.constant(expr) {
                return Some(Directive::Personality(Personality::Compact(index as u8)));
            }
            cx.error(span, "`.personalityindex` expects 0, 1 or 2");
            return None;
        }
        _ => {}
    }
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
    personality: Option<Personality>,
    handler: Option<SectionId>,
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
                personality: None,
                handler: None,
                prologue: Vec::new(),
            });
            return;
        }
        let Some(mut frame) = self.arm_frame.take() else {
            self.diags
                .error(span, "unwind directive outside `.fnstart`");
            return;
        };
        match op {
            _ if frame.section != self.cur && frame.handler != Some(self.cur) => self.diags.error(
                span,
                "unwind directive in a different section from `.fnstart`",
            ),
            Directive::End => {
                if frame.handler.is_some() {
                    self.change_section(frame.section);
                } else if let Err(msg) = self.emit_arm_unwind(&frame, false) {
                    self.diags.error(span, msg);
                }
                return;
            }
            _ if frame.handler.is_some() => {
                self.diags
                    .error(span, "unwind annotations must precede `.handlerdata`");
            }
            Directive::Personality(personality) => {
                if frame.personality.is_some() {
                    self.diags.error(
                        span,
                        "multiple unwind personalities or `.cantunwind` directives",
                    );
                } else {
                    frame.personality = Some(personality);
                }
            }
            Directive::HandlerData => {
                if matches!(frame.personality, Some(Personality::CantUnwind)) {
                    self.diags
                        .error(span, "`.handlerdata` conflicts with `.cantunwind`");
                } else {
                    // The caller's data immediately follows the unwind words.
                    // Leave labels and expressions to the normal data parser.
                    match self.emit_arm_unwind(&frame, true) {
                        Ok(ext) => {
                            self.change_section(ext);
                            frame.handler = Some(ext);
                        }
                        Err(msg) => self.diags.error(span, msg),
                    }
                }
            }
            _ => frame.prologue.push(op),
        }
        self.arm_frame = Some(frame);
    }

    fn unwind_section(
        &mut self,
        code: SectionId,
        kind: SectionKind,
    ) -> Result<SectionId, &'static str> {
        let section = self.section(code);
        let (group, comdat) = (section.group, section.comdat);
        let suffix = self.interner.get(section.name);
        let table = if kind == EXIDX { "exidx" } else { "extab" };
        let name = if let Some(key) = suffix.strip_prefix(".gnu.linkonce.t.") {
            format!(".gnu.linkonce.arm{table}.{key}")
        } else {
            let suffix = if suffix == ".text" { "" } else { suffix };
            format!(".ARM.{table}{suffix}")
        };
        let name = self.interner.intern(&name);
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
        let previous = std::mem::replace(&mut self.cur, id);
        self.map_data_frag();
        self.cur = previous;
        Ok(id)
    }

    /// Emit the index entry and return the section containing the program.
    /// Requesting descriptors always puts the program in the handling table.
    fn emit_arm_unwind(&mut self, frame: &Frame, handler: bool) -> Result<SectionId, &'static str> {
        let span = frame.span;
        let idx = self.unwind_section(frame.section, EXIDX)?;
        let prel = FixupKind::pcrel(4, 0)
            .with_field(31, 1)
            .with_reloc(reloc::PREL31);
        let start = self.exprs.alloc(ExprKind::SymId(frame.start), span);
        if matches!(frame.personality, Some(Personality::CantUnwind)) {
            self.section_mut(idx).emit_fixup(4, start, prel, span);
            self.section_mut(idx).emit_bytes(&1u32.to_le_bytes(), span);
            return Ok(idx);
        }

        let ops = program(&frame.prologue)?;
        let personality = frame
            .personality
            .unwrap_or(Personality::Compact(u8::from(ops.len() > 3)));
        let mut data = match personality {
            Personality::CantUnwind => unreachable!(),
            Personality::Compact(0) if ops.len() > 3 => {
                return Err("ARM personality 0 permits at most three unwind bytes");
            }
            Personality::Compact(0) => vec![0x80],
            Personality::Compact(i) => vec![0x80 | i, extra_words(ops.len(), 2)?],
            Personality::Generic(_) => vec![extra_words(ops.len(), 3)?],
        };
        if let Personality::Compact(i) = personality {
            let name = self.interner.intern(&format!("__aeabi_unwind_cpp_pr{i}"));
            let expr = self.exprs.alloc(ExprKind::Sym(name), span);
            self.section_mut(idx)
                .emit_fixup(0, expr, FixupKind::data(0).linker_only(), span);
        }
        self.section_mut(idx).emit_fixup(4, start, prel, span);
        let target = if !handler && matches!(personality, Personality::Compact(0)) {
            idx
        } else {
            let ext = self.unwind_section(frame.section, SectionKind::Progbits)?;
            // A previous function's descriptors can end mid-word.
            self.section_mut(ext).push(Fragment::new(
                FragKind::Align {
                    align: 4,
                    fill: vec![0],
                    max_skip: None,
                    pad: 0,
                    nop_state: None,
                },
                span,
            ));
            let previous = self.cur;
            self.cur = ext;
            let here = self.anon_label(span);
            self.cur = previous;
            let expr = self.exprs.alloc(ExprKind::SymId(here), span);
            self.section_mut(idx).emit_fixup(4, expr, prel, span);
            if let Personality::Generic(name) = personality {
                let routine = self.exprs.alloc(ExprKind::Sym(name), span);
                self.section_mut(ext).emit_fixup(4, routine, prel, span);
            }
            ext
        };
        // EHABI orders instruction bytes from the most significant byte of
        // each word. Both ARM backends currently write little-endian words.
        data.extend(ops);
        data.resize(data.len().next_multiple_of(4), FINISH);
        if !handler && target != idx && matches!(personality, Personality::Compact(_)) {
            data.extend([0; 4]); // empty descriptor list
        }
        for word in data.as_chunks_mut::<4>().0 {
            word.reverse();
        }
        self.section_mut(target).emit_bytes(&data, span);
        Ok(target)
    }
}

// The generic model fits one more byte in the first word than PR1 and PR2.
const MAX_PROGRAM: usize = 3 + 4 * 255;
const TOO_LONG: &str = "ARM unwind program exceeds the eight-bit word count";

fn extra_words(len: usize, first: usize) -> Result<u8, &'static str> {
    u8::try_from(len.saturating_sub(first).div_ceil(4)).map_err(|_| TOO_LONG)
}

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
