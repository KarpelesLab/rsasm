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
use crate::lexer::{Punct, TokKind};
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

#[derive(Clone, Debug)]
pub enum Directive {
    Start,
    End,
    Personality(Personality),
    HandlerData,
    /// Stack effect and the ordered bytes undoing a single operation.
    Restore(i32, Vec<u8>),
    Pad(i32),
    MovSp(u8, i32),
    SetFp(u8, u8, i32),
}

fn raw(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<Directive> {
    let span = cur.remaining_span();
    let expr = cx.expr_parser().parse(cur)?;
    let Some(offset) = cx.constant(expr).and_then(|n| i32::try_from(n).ok()) else {
        cx.error(span, "`.unwind_raw` expects a signed 32-bit stack offset");
        return None;
    };
    let mut bytes = Vec::new();
    while cur.eat_punct(Punct::Comma).is_some() {
        let expr = cx.expr_parser().parse(cur)?;
        let Some(byte) = cx.constant(expr).and_then(|n| u8::try_from(n).ok()) else {
            cx.error(cx.exprs.span(expr), "expected an unwind byte from 0 to 255");
            return None;
        };
        if bytes.len() == MAX_PROGRAM {
            cx.error(span, TOO_LONG);
            return None;
        }
        bytes.push(byte);
    }
    if bytes.is_empty() {
        cx.error(span, "`.unwind_raw` expects at least one opcode byte");
        return None;
    }
    Some(Directive::Restore(offset, bytes))
}

fn auth_code(cx: &AsmCtx<'_>, kind: TokKind) -> bool {
    matches!(kind, TokKind::Ident(n) if cx.name(n).eq_ignore_ascii_case("ra_auth_code"))
}

/// The PAC pseudo-register occupies a word in the save area, at the
/// position written in the list. Keep the two core register groups separate.
fn authenticated_save(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<Directive> {
    let span = cur.advance().span; // `{`
    let mut before = None;
    let mut mask = 0;
    loop {
        if auth_code(cx, cur.peek().kind) {
            if before.is_some() {
                cx.error(cur.peek().span, "duplicate `ra_auth_code` in register list");
                return None;
            }
            cur.advance();
            before = Some(mask);
            mask = 0;
        } else {
            let group = Parser { cx, suffixes: &[] }.register_range(cur)?;
            if group & (mask | before.unwrap_or_default()) != 0 {
                cx.error(span, "duplicate register in `.save`");
                return None;
            }
            mask |= group;
        }
        if cur.eat_punct(Punct::RBrace).is_some() {
            break;
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            cx.error(cur.peek().span, "expected `,` or `}` in a register list");
            return None;
        }
    }
    let Some(before) = before else {
        cx.error(span, "expected `ra_auth_code` inside the register list");
        return None;
    };
    let mut bytes = Vec::new();
    pop_core(&mut bytes, before);
    bytes.push(0xb4);
    pop_core(&mut bytes, mask);
    let words = (mask | before).count_ones() + 1;
    Some(Directive::Restore(4 * words as i32, bytes))
}

pub(super) fn parse(cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> Option<Directive> {
    let span = cur.remaining_span();
    match name {
        ".fnstart" => return Some(Directive::Start),
        ".fnend" => return Some(Directive::End),
        ".handlerdata" => return Some(Directive::HandlerData),
        ".unwind_raw" => return raw(cx, cur),
        ".pacspval" => return Some(Directive::Restore(0, vec![0xb5])),
        ".save"
            if cur.check_punct(Punct::LBrace)
                && cur.rest().iter().any(|t| auth_code(cx, t.kind)) =>
        {
            return authenticated_save(cx, cur);
        }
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
    let frame = |fp: &super::Operand, rest: &[super::Operand]| {
        let r = fp.reg().filter(|&r| !matches!(r, reg::PC | reg::SP))?;
        let n = match rest {
            [] => 0,
            [arg] => offset(arg)?,
            _ => return None,
        };
        Some((r, n))
    };
    if !ops.iter().any(|op| op.writeback) {
        match (name, ops.as_slice()) {
            (".save" | ".vsave", [list]) => match list.kind {
                OperandKind::List { mask, user: false } if name == ".save" => {
                    let mut bytes = Vec::new();
                    pop_core(&mut bytes, mask);
                    return Some(Directive::Restore(4 * mask.count_ones() as i32, bytes));
                }
                OperandKind::VecList {
                    kind,
                    first,
                    count,
                    lane: None,
                    spaced: false,
                    all: false,
                    ..
                } => match (name, kind) {
                    (".vsave", VecKind::D) => return Some(pop_vector(first, count)),
                    (".vsave", VecKind::Q) => return Some(pop_vector(2 * first, 2 * count)),
                    (".save", VecKind::D) if first + count <= 16 => {
                        // FSTMFDX saves an extra word and can only name d0-d15.
                        let bytes = if first == 8 {
                            vec![0xb8 | (count - 1)]
                        } else {
                            vec![0xb3, first << 4 | (count - 1)]
                        };
                        return Some(Directive::Restore(8 * i32::from(count) + 4, bytes));
                    }
                    _ => {}
                },
                _ => {}
            },
            (".movsp", [fp, rest @ ..]) => {
                if let Some((r, n)) = frame(fp, rest) {
                    return Some(Directive::MovSp(r, n));
                }
            }
            (".pad", [n]) => {
                if let Some(bytes) = offset(n) {
                    return Some(Directive::Pad(bytes));
                }
            }
            (".setfp", [fp, base, rest @ ..]) => {
                if let Some((r, n)) = frame(fp, rest)
                    && let Some(base) = base.reg()
                {
                    return Some(Directive::SetFp(r, base, n));
                }
            }
            _ => {}
        }
    }
    let why = match name {
        ".pad" => "expected a constant multiple of four",
        ".movsp" => "expected a register and an optional word-aligned offset",
        ".setfp" => "expected a frame register, base register and an optional word-aligned offset",
        ".vsave" => "expected a contiguous list of D or Q registers",
        _ => "expected a core register list or a contiguous list within d0-d15",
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
    prologue: Prologue,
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
                prologue: Prologue::default(),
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
            _ => {
                if let Err(msg) = frame.prologue.record(op) {
                    self.diags.error(span, msg);
                }
            }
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

        let ops = frame.prologue.program()?;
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
    if bytes % 4 != 0 {
        return Err("ARM unwind stack adjustment must be a multiple of four");
    }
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

fn pop_vector(first: u8, count: u8) -> Directive {
    // VSTMFD saves only the registers. Each encoding names a range in
    // one bank. Restore the lower bank first if the list crosses d15.
    let end = first + count;
    let mut bytes = Vec::new();
    if first == 8 && end <= 16 {
        bytes.push(0xd0 | (count - 1));
    } else {
        if first < 16 {
            bytes.extend([0xc9, first << 4 | (end.min(16) - first - 1)]);
        }
        if end > 16 {
            let high = first.max(16);
            bytes.extend([0xc8, (high - 16) << 4 | (end - high - 1)]);
        }
    }
    Directive::Restore(8 * i32::from(count), bytes)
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

/// Stack positions at a register save. The unwinder starts at `after` and
/// executes the opcodes in source order to recover `before`.
struct Save {
    before: i64,
    after: i64,
    opcodes: Vec<u8>,
}

#[derive(Default)]
struct Prologue {
    depth: i64,
    saved_sp: Option<(u8, i64)>,
    fp: Option<(u8, i64)>,
    saves: Vec<Save>,
}

impl Prologue {
    fn record(&mut self, op: Directive) -> Result<(), &'static str> {
        let (delta, opcodes) = match op {
            Directive::SetFp(reg, from, offset) => {
                let at = match self.fp.or(self.saved_sp) {
                    _ if from == reg::SP => self.depth,
                    Some((r, at)) if from == r => at,
                    _ => {
                        return Err(
                            "`.setfp` requires sp or the most recent frame register as base",
                        );
                    }
                };
                self.fp = Some((reg, at - i64::from(offset)));
                return Ok(());
            }
            Directive::MovSp(reg, offset) => {
                if self.saved_sp.is_some() || self.fp.is_some() {
                    return Err("only one `.movsp` is allowed, before any `.setfp`");
                }
                self.saved_sp = Some((reg, self.depth - i64::from(offset)));
                (0, vec![0x90 | reg])
            }
            Directive::Pad(bytes) => {
                self.depth += i64::from(bytes);
                return Ok(());
            }
            Directive::Restore(bytes, opcodes) => (bytes, opcodes),
            _ => unreachable!(),
        };
        let before = self.depth;
        self.depth += i64::from(delta);
        self.saves.push(Save {
            before,
            after: self.depth,
            opcodes,
        });
        Ok(())
    }

    fn program(&self) -> Result<Vec<u8>, &'static str> {
        let mut out = Vec::new();
        // A frame pointer can be set midway through the prologue, before
        // another register bank is saved. Recover its position first.
        let mut depth = self.depth;
        if let Some((reg, at)) = self.fp {
            out.push(0x90 | reg);
            depth = at;
        }
        for save in self.saves.iter().rev() {
            adjust(&mut out, depth - save.after)?;
            if out.len() + save.opcodes.len() > MAX_PROGRAM {
                return Err(TOO_LONG);
            }
            out.extend_from_slice(&save.opcodes);
            depth = save.before;
        }
        adjust(&mut out, depth)?;
        if out.len() > MAX_PROGRAM {
            return Err(TOO_LONG);
        }
        Ok(out)
    }
}
