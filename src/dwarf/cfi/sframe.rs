//! SFrame version 3 for AMD64. The settled CFI program supplies the PC
//! advances, the relative offsets, and the target's initial rules. An FDE
//! uses one encoding throughout, so collect its rows before deciding if
//! the compact AMD64 defaults suffice or flexible rules are necessary.

use super::{Assembler, Blob, Escape, Fde, Insn, SectionFlags, Span};
use crate::dwarf::CfiTarget;
use crate::section::SectionKind;

const SHT_GNU_SFRAME: u32 = 0x6fff_fff4;
const FP: u32 = 6;
const SP: u32 = 7;
const RA: u32 = 16;
const FIXED_RA: Rule = Rule {
    control: 2,
    offset: -8,
};
const NO_CFA: &str = "a CFA change needs a previous .cfi_def_cfa";

/// A v3 flexible recovery rule. Bit 0 selects a DWARF register (bits
/// 3 and up) as the base instead of the CFA. Bit 1 dereferences the sum.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Rule {
    control: u32,
    offset: i32,
}

fn offset32(offset: i64) -> Result<i32, &'static str> {
    i32::try_from(offset).map_err(|_| "stack offset exceeds the signed 32-bit SFrame range")
}

impl Rule {
    fn register(reg: u32, offset: i32) -> Result<Self, &'static str> {
        let control = reg
            .checked_mul(8)
            .ok_or("SFrame register number too large")?
            | 1;
        Ok(Self { control, offset })
    }

    /// Data words within a row have one shared width. The control word is
    /// unsigned, whereas each offset is signed.
    fn width(self) -> u8 {
        if u8::try_from(self.control).is_ok() && i8::try_from(self.offset).is_ok() {
            0
        } else if u16::try_from(self.control).is_ok() && i16::try_from(self.offset).is_ok() {
            1
        } else {
            2
        }
    }

    fn write(self, b: &mut Blob, width: usize, flex: bool) {
        if flex {
            b.int(self.control.into(), width);
        }
        b.int(self.offset as u64, width);
    }
}

#[derive(Clone, Copy)]
struct State {
    cfa: Option<Rule>,
    fp: Option<Rule>,
    /// None specifically means the return address is undefined, the
    /// terminal row of a stack trace.
    ra: Option<Rule>,
}

impl State {
    fn flexible(self) -> bool {
        self.cfa
            .is_some_and(|c| !matches!(c.control >> 3, FP | SP) || c.control & 2 != 0)
            || self.fp.is_some_and(|f| f.control != 2)
            || self.ra.is_some_and(|r| r != FIXED_RA)
    }

    fn write(self, b: &mut Blob, flex: bool) {
        let (Some(cfa), Some(ra)) = (self.cfa, self.ra) else {
            b.u8(0); // No data words for an undefined RA.
            return;
        };
        let width_code = cfa
            .width()
            .max(ra.width())
            .max(self.fp.map_or(0, Rule::width));
        let width = 1 << width_code;
        let mut info = width_code << 5;
        if flex {
            // Each explicit rule has a control and offset pair. Insert a
            // single zero when the FP follows an implicit RA.
            let words = match (ra == FIXED_RA, self.fp.is_some()) {
                (true, false) => 2,
                (false, false) => 4,
                (true, true) => 5,
                (false, true) => 6,
            };
            info |= words << 1;
        } else {
            info |= if self.fp.is_some() { 4 } else { 2 };
            info |= u8::from(cfa.control >> 3 == SP);
        }
        b.u8(info);
        cfa.write(b, width, flex);
        if ra != FIXED_RA {
            ra.write(b, width, true);
        } else if flex && self.fp.is_some() {
            b.int(0, width);
        }
        if let Some(fp) = self.fp {
            fp.write(b, width, flex);
        }
    }

    /// Apply one resolved GNU CFI instruction. Return whether this
    /// location has a recovery rule to write before the next advance.
    fn apply(&mut self, insn: &Insn, stack: &mut Vec<Self>) -> Result<bool, &'static str> {
        match *insn {
            Insn::DefCfa(r, o) => self.cfa = Some(Rule::register(r, offset32(o)?)?),
            Insn::DefCfaRegister(r) => {
                let offset = self.cfa.ok_or(NO_CFA)?.offset;
                self.cfa = Some(Rule::register(r, offset)?);
            }
            Insn::DefCfaOffset(o) => self.cfa.as_mut().ok_or(NO_CFA)?.offset = offset32(o)?,
            Insn::Offset(r @ (FP | RA), o) => {
                let rule = Rule {
                    control: 2,
                    offset: offset32(o)?,
                };
                if r == FP {
                    self.fp = Some(rule);
                } else {
                    self.ra = Some(rule);
                }
            }
            Insn::Register(FP, r) => self.fp = Some(Rule::register(r, 0)?),
            Insn::Register(RA, r) => self.ra = Some(Rule::register(r, 0)?),
            Insn::Register(SP, _) => return Err("cannot recover SP with .cfi_register"),
            Insn::Restore(FP) | Insn::SameValue(FP) => self.fp = None,
            Insn::Restore(RA) => self.ra = Some(FIXED_RA),
            Insn::Undefined(RA) => self.ra = None,
            Insn::Undefined(FP | SP) => return Err("undefined frame or stack pointer"),
            Insn::SameValue(RA) => {
                return Err("unsupported .cfi_same_value for the return address");
            }
            Insn::ValOffset(FP | SP | RA, _) => return Err("unsupported .cfi_val_offset rule"),
            Insn::RememberState => {
                stack.push(*self);
                return Ok(false);
            }
            Insn::RestoreState => *self = stack.pop().ok_or("missing saved frame state")?,
            Insn::Escape(ref fields) => return self.escape(fields),
            Insn::ValAddress(..) => return Err("unsupported .cfi_val_encoded_addr"),
            Insn::DefAsCfa(..) => return Err("unsupported address space for the CFA"),
            Insn::WindowSave | Insn::NegateRaStateWithPc => {
                return Err("unsupported target-specific CFI operation");
            }
            Insn::Offset(..)
            | Insn::Register(..)
            | Insn::ValOffset(..)
            | Insn::Restore(_)
            | Insn::SameValue(_)
            | Insn::Undefined(_)
            | Insn::Label(..)
            | Insn::Mark => return Ok(false),
            Insn::Advance(_)
            | Insn::AdvanceReloc(_)
            | Insn::AdjustCfaOffset(_)
            | Insn::RelOffset(..) => {
                unreachable!("advances handled separately and relative directives resolved")
            }
        }
        Ok(true)
    }

    /// GCC uses these byte sequences when dynamic stack realignment
    /// requires an indirect CFA or a register-relative save slot. Accept
    /// only a complete, constant DWARF expression with these semantics.
    fn escape(&mut self, fields: &[Escape]) -> Result<bool, &'static str> {
        const UNSUPPORTED: &str = "unsupported .cfi_escape expression";
        let [Escape::Bytes(bytes)] = fields else {
            return Err("relocatable .cfi_escape operands");
        };
        if bytes.iter().all(|&v| v == 0) {
            // DW_CFA_nop
            return Ok(false);
        }
        let (target, expr, memory) = match bytes.as_slice() {
            // DW_CFA_GNU_args_size is harmless when zero or the CFA
            // is FP-relative. DW_CFA_val_offset for unrelated registers
            // doesn't affect any tracked rule. Require complete operands.
            [0x2e, 0] => return Ok(false),
            [0x2e, 1..=127] if self.cfa.is_some_and(|c| c.control >> 3 == FP) => return Ok(false),
            [0x14, r @ 0..=127, 0..=127] if !matches!(u32::from(*r), FP | SP | RA) => {
                return Ok(false);
            }
            // DW_CFA_def_cfa_expression and DW_CFA_expression. The length
            // and register operands must each fit one ULEB128 byte here.
            [0x0f, n @ 0..=127, expr @ ..] if usize::from(*n) == expr.len() => (None, expr, false),
            [0x10, r @ 0..=127, n @ 0..=127, expr @ ..] if usize::from(*n) == expr.len() => {
                match u32::from(*r) {
                    SP => return Err("unsupported .cfi_escape stack pointer rule"),
                    reg @ (FP | RA) => (Some(reg), expr, true),
                    _ => return Ok(false),
                }
            }
            _ => return Err(UNSUPPORTED),
        };
        // DW_OP_breg0..31 followed by an SLEB128 offset. For an indirect
        // CFA recognize GCC's FP-based realignment rule ending in
        // DW_OP_deref. DW_CFA_expression already dereferences the result.
        let [op @ 0x70..=0x8f, data @ ..] = expr else {
            return Err(UNSUPPORTED);
        };
        let last = data
            .iter()
            .take(5)
            .position(|&b| b & 0x80 == 0)
            .ok_or(UNSUPPORTED)?;
        let mut value = 0i64;
        for (i, byte) in data[..=last].iter().enumerate() {
            value |= i64::from(byte & 0x7f) << (7 * i);
        }
        if data[last] & 0x40 != 0 {
            value -= 1i64 << (7 * (last + 1));
        }
        let mut rule = Rule::register(u32::from(op - 0x70), offset32(value)?)?;
        match &data[last + 1..] {
            [] if memory => rule.control |= 2,
            [0x06] if !memory && *op == 0x76 => rule.control |= 2,
            _ => return Err(UNSUPPORTED),
        }
        match target {
            None => self.cfa = Some(rule),
            Some(FP) => self.fp = Some(rule),
            Some(_) => self.ra = Some(rule),
        }
        Ok(true)
    }
}

/// A GNU advance finishes the rules at the preceding address and starts
/// a fresh row. Intermediate rows that only save unrelated registers
/// carry no new information. GNU as keeps the final row in either case.
fn rows(insns: &[Insn], size: u32) -> Result<Vec<(u32, State)>, &'static str> {
    let mut out = Vec::new();
    let mut state = State {
        cfa: None,
        fp: None,
        ra: Some(FIXED_RA),
    };
    let mut stack = Vec::new();
    let mut pc = 0u32;
    let mut changed = false;
    for insn in insns {
        if let Insn::Advance(delta) = insn {
            if changed && (state.cfa.is_some() || state.ra.is_none()) {
                out.push((pc, state));
                if out.len() > usize::from(u16::MAX) {
                    return Err("more than 65535 rows in one function");
                }
            }
            changed = false;
            if *delta > u64::from(size - pc) {
                return Err("frame row outside its function");
            }
            pc += *delta as u32;
        } else {
            changed |= state.apply(insn, &mut stack)?;
        }
    }
    if state.cfa.is_some() || state.ra.is_none() {
        out.push((pc, state));
    }
    if out.len() > usize::from(u16::MAX) {
        return Err("more than 65535 rows in one function");
    }
    Ok(out)
}

impl Assembler {
    pub(in crate::dwarf) fn wants_sframe(&self) -> bool {
        self.options.sframe.unwrap_or(self.dwarf.cfi.gnu_sframe)
    }

    pub(super) fn emit_sframe(&mut self, cfi: &CfiTarget, frames: &[Fde]) {
        if self.section_id(".sframe").is_some() {
            self.diags
                .error(Span::DUMMY, "source already defines an .sframe section");
            return;
        }
        let endian = self.target().endian();
        let mut table = Blob::new(endian);
        let mut data = Blob::new(endian);
        // Magic, version 3, PC-relative starts, little-endian AMD64,
        // variable FP, fixed RA at CFA - 8, no auxiliary header.
        table
            .bytes
            .extend_from_slice(&[0xe2, 0xde, 3, 4, 3, 0, FIXED_RA.offset as u8, 0]);
        table.bytes.resize(28, 0);
        let mut nframes = 0u64;
        let mut nrows = 0u64;
        for (idx, frame) in frames.iter().enumerate() {
            let start = self.pos_offset(frame.start);
            let end = frame.end.map_or(start, |pos| self.pos_offset(pos));
            let insns = self.gnu_insns(frame, cfi);
            if !self.dwarf.cfi.gnu_eh_frame
                && self
                    .dwarf
                    .cfi
                    .gnu_debug_from
                    .is_none_or(|first| idx < first)
            {
                for insn in &insns {
                    if let Insn::Label(_, span) = insn {
                        self.diags
                            .error(*span, ".cfi_label requires a DWARF frame section");
                    }
                }
            }
            let Some(size) = end.checked_sub(start).and_then(|v| u32::try_from(v).ok()) else {
                self.diags.warning(
                    frame.span,
                    "omitting SFrame entry because the function size exceeds 32 bits",
                );
                continue;
            };
            let result = if frame.ra_column.is_some_and(|reg| reg != RA) {
                Err("nonstandard .cfi_return_column")
            } else {
                rows(&insns, size)
            };
            let rows = match result {
                Ok(value) => value,
                // Signal trampolines must remain recognizable even when a
                // platform-specific unwinder must supply the actual rules.
                Err(reason) if frame.signal => {
                    self.diags.warning(
                        frame.span,
                        format!("keeping only the SFrame signal marker due to {reason}"),
                    );
                    Vec::new()
                }
                Err(reason) => {
                    self.diags
                        .warning(frame.span, format!("omitting SFrame entry due to {reason}"));
                    continue;
                }
            };
            nframes += 1;
            nrows += rows.len() as u64;
            // The v3 index uses a signed PC64 relocation against each
            // function's own section plus its final offset in that section.
            let begin = self.pos_expr(frame.start, 0);
            table.fixup(8, begin, self.pcrel_kind(8));
            table.int(size.into(), 4);
            table.int(data.len(), 4);

            let addr_code = match size {
                0..=255 => 0,
                256..=65535 => 1,
                _ => 2,
            };
            let flex = rows.iter().any(|(_, state)| state.flexible());
            data.int(rows.len() as u64, 2);
            data.u8(addr_code | u8::from(frame.signal) << 7);
            data.u8(u8::from(flex));
            data.u8(0); // no repeated instruction block
            for (pc, state) in rows {
                data.int(pc.into(), 1 << addr_code);
                state.write(&mut data, flex);
            }
            if nrows > u64::from(u32::MAX) || table.len() + data.len() > u64::from(u32::MAX) {
                self.diags
                    .error(frame.span, "SFrame table exceeds 32-bit limits");
                return;
            }
        }
        // The two subsection offsets are relative to the end of the
        // header. The descriptor index starts immediately after it.
        table.patch(8, nframes, 4);
        table.patch(12, nrows, 4);
        table.patch(16, data.len(), 4);
        table.patch(24, table.len() - 28, 4);
        table.bytes.append(&mut data.bytes);
        let flags = SectionFlags {
            alloc: true,
            ..SectionFlags::default()
        };
        let section = self.dwarf_section(".sframe", flags, 0, 8);
        self.section_mut(section).kind = SectionKind::Elf(SHT_GNU_SFRAME);
        self.push_blob(section, table, Span::DUMMY);
    }
}
