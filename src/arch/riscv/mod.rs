//! RISC-V, RV32 and RV64. `EM_RISCV`.
//!
//! The backend selects an ISA from the RV32/RV64 integer bases, profiles
//! and extensions. Scalar, floating-point, compressed and vector forms
//! share one operand parser and relocation model. The GNU syntax includes
//! pseudo-instructions and explicit `.insn` formats.
//!
//! Two things shape the code more than anything else.
//!
//! *Immediates are scattered.* Almost no field is contiguous, so the word is
//! built with the immediate zeroed and the placement lives in a scatter
//! function (see [`encode`]) that runs whether the value is known now or
//! arrives from the linker.
//!
//! *Compression can be implicit or explicit.* Source says
//! `add a0, a0, a1`; the assembler emits two bytes because a compressed form
//! of exactly that instruction exists. [`compress`] does that as a peephole
//! over finished words, and branches — whose displacement is not known until
//! layout runs — instead offer both widths as relaxation candidates.
//! Explicit C mnemonics have their own operand checks and use the same
//! field encoders.

pub mod asm;
pub mod compress;
mod csr;
pub mod encode;
mod float;
pub mod insn;
mod isa;
mod isa_data;
pub mod matint;
pub mod operand;
pub mod pseudo;
mod raw;
pub mod reg;
pub mod reloc;
mod vector;

use crate::arch::{
    ArchState, Architecture, AsmCtx, CpuOption, Endian, FlatModifier, InsnRequest, Request, Syntax,
    TargetFlag,
};
use crate::cursor::Cursor;
use crate::dwarf::{CfiTarget, DwarfTarget, Flavor, cfi, numbered_register};
use crate::lexer::{Punct, TokKind};
use crate::section::Variant;
use asm::Asm;
use insn::Kind;
use isa::{Isa, PIC, RELAX};
use isa_data::Ext;
use operand::Operands;
use pseudo::Handled;

pub const NAMES: &[&str] = &["riscv32", "riscv64"];

pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let (xlen, select_isa) = match name {
        "riscv32" | "rv32" => (32, false),
        "riscv64" | "rv64" | "riscv" => (64, false),
        _ if name.starts_with("rv32") => (32, true),
        _ if name.starts_with("rv64") => (64, true),
        _ => {
            let (_, base) = isa_data::PROFILES
                .iter()
                .find(|(n, _)| name.starts_with(n))?;
            (if base.starts_with("rv32") { 32 } else { 64 }, true)
        }
    };
    let mut initial = ArchState {
        bits: xlen,
        syntax: Syntax::Att,
        features: 0,
        cpu_features: isa::default_set(xlen),
        intel_register_prefix: false,
        used: 1, // EF_RISCV_RVC
        private: 0,
    };
    let mut tags = Vec::new();
    if select_isa {
        let isa = Isa::parse(name, xlen).ok()?;
        isa.select(&mut initial, true);
        tags.push(isa.canonical(xlen));
        initial.private = 1;
    }
    Some(Box::new(Riscv {
        initial,
        tags: std::sync::Mutex::new(tags),
    }))
}

pub struct Riscv {
    initial: ArchState,
    // Command-line ISA tags can contain arbitrary extension versions.
    // Keep these immutable strings local to the backend, indexed by the
    // selecting ArchState. Instruction assembly only reads its bit set.
    tags: std::sync::Mutex<Vec<String>>,
}

fn rvc_enabled(state: &ArchState) -> bool {
    isa::has(state, Ext::Zca)
}

/// Whether `.option pic` is in effect.
pub(super) fn pic_enabled(state: &ArchState) -> bool {
    state.cpu_features[2] & PIC != 0
}

/// Whether the linker may relax what is assembled here: `.option relax`,
/// which GNU as starts a file with.
fn relax_enabled(state: &ArchState) -> bool {
    state.cpu_features[2] & RELAX != 0
}

impl crate::arch::sealed::Sealed for Riscv {}

impl Architecture for Riscv {
    fn name(&self) -> &'static str {
        if self.initial.bits == 64 {
            "riscv64"
        } else {
            "riscv32"
        }
    }

    fn aliases(&self) -> &'static [&'static str] {
        if self.initial.bits == 32 {
            &["rv32", "rv32i", "rv32e", "rv32g", "rv32gc"]
        } else {
            &["rv64", "riscv", "rv64i", "rv64e", "rv64g", "rv64gc"]
        }
    }

    fn endian(&self) -> Endian {
        Endian::Little
    }

    fn pointer_bytes(&self, _state: &ArchState) -> u8 {
        self.initial.bits / 8
    }

    fn initial_state(&self) -> ArchState {
        self.initial.clone()
    }

    fn select_option(
        &self,
        state: &mut ArchState,
        opt: CpuOption,
        name: &str,
    ) -> Result<(), String> {
        if opt != CpuOption::Arch {
            return Err(format!(
                "`{}` is not an option of the {} backend",
                opt.flag(),
                self.name()
            ));
        }
        let isa = Isa::parse(name, self.initial.bits)?;
        let mut tags = self.tags.lock().unwrap();
        tags.push(isa.canonical(self.initial.bits));
        state.private = tags.len() as u64;
        isa.select(state, true);
        Ok(())
    }

    fn select_flag(&self, state: &mut ArchState, flag: TargetFlag) -> bool {
        let (mask, enabled) = match flag {
            TargetFlag::Relax(enabled) => (RELAX, enabled),
            TargetFlag::Pic(enabled) => (PIC, enabled),
            #[cfg(feature = "x86")]
            TargetFlag::X86RelaxRelocations(_) | TargetFlag::X86(_) => return false,
            #[cfg(feature = "avr")]
            TargetFlag::Avr(_) => return false,
            #[cfg(feature = "msp430")]
            TargetFlag::Msp430(_) => return false,
            #[cfg(feature = "rx")]
            TargetFlag::Rx(_) => return false,
            #[cfg(feature = "sparc")]
            TargetFlag::SparcMemoryModel(_) => return false,
            TargetFlag::CsrCheck(enabled) => (isa::CSR_CHECK, enabled),
        };
        if enabled {
            state.cpu_features[2] |= mask;
        } else {
            state.cpu_features[2] &= !mask;
        }
        true
    }

    fn supports_syntax(&self, syntax: Syntax) -> bool {
        // There is only one RISC-V operand syntax; Intel mode is meaningless
        // here, so it is not offered.
        syntax == Syntax::Att
    }

    fn elf_machine(&self) -> u16 {
        243 // EM_RISCV
    }

    /// The ISA tag describes the file-wide architecture. Local
    /// `.option arch` settings never overwrite it, even without a pop.
    fn elf_attributes(&self, state: &ArchState) -> Vec<crate::arch::AttrSection> {
        let selected = state
            .private
            .checked_sub(1)
            .and_then(|n| self.tags.lock().unwrap().get(n as usize).cloned());
        let arch = selected.unwrap_or_else(|| {
            let default = if self.initial.bits == 32 {
                "rv32imafdc"
            } else {
                "rv64imafdc"
            };
            Isa::parse(default, self.initial.bits)
                .unwrap()
                .canonical(self.initial.bits)
        });
        vec![crate::arch::AttrSection::attributes(
            ".riscv.attributes",
            "riscv",
            vec![(TAG_ARCH, crate::arch::AttrValue::Str(arch))],
        )]
    }

    fn elf_flags(&self, state: &ArchState) -> u32 {
        isa::elf_flags(state)
    }

    fn align_is_log2(&self) -> bool {
        true
    }

    /// A relaxing linker deletes instructions, so an alignment it will move
    /// code under is left to it, as `riscv_frag_align_code` leaves it: the
    /// assembler reaches the width of the shortest instruction, two bytes
    /// with compressed instructions and four without, and the linker takes
    /// back as much of the padding after that as it needs to.
    ///
    /// Nothing is left to the linker where the alignment is no wider than
    /// that shortest instruction, since no relaxation can disturb it, nor
    /// under `.option norelax`, where there is no relaxation to disturb it.
    fn align_reloc(
        &self,
        state: &ArchState,
        align: u64,
    ) -> Option<(u64, crate::section::FixupKind)> {
        let unit = if rvc_enabled(state) { 2 } else { 4 };
        (relax_enabled(state) && align > unit).then(|| (unit, encode::kind_align()))
    }

    /// llvm-mc, the reference, aligns `.text` to the size of the shortest
    /// instruction in effect when the file starts: 2 bytes with compressed
    /// instructions, 4 without. GNU as does the same.
    fn section_align(
        &self,
        state: &ArchState,
        name: &str,
        _flags: &crate::section::SectionFlags,
    ) -> u64 {
        match name {
            ".text" if rvc_enabled(state) => 2,
            ".text" => 4,
            _ => 1,
        }
    }

    fn word_bytes(&self) -> u8 {
        4
    }

    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        reloc::data(size, pcrel)
    }

    fn difference_relocs(&self, kind: &crate::section::FixupKind) -> Option<(u32, u32)> {
        reloc::difference(kind)
    }

    /// A relaxing linker deletes instructions, so a distance across one is
    /// not known here. Both references keep such a difference as its two
    /// symbols; what they disagree on is how hard they look. GNU as defers
    /// every difference of two labels in a code section
    /// (`TC_FORCE_RELOCATION_SUB_SAME` tests `SEC_CODE` and nothing else),
    /// whether or not anything between them can be shortened and even under
    /// `.option norelax`, while llvm-mc walks what lies between the two
    /// labels and folds the difference where none of it is an instruction a
    /// linker may rewrite. rsasm follows llvm-mc, the reference its RISC-V
    /// objects are compared against: a difference GNU as defers and this
    /// folds is one the linker would have worked out to the same number, so
    /// the linked program is the same either way.
    fn defers_difference(
        &self,
        kind: &crate::section::FixupKind,
        _symbols_in: &crate::section::SectionFlags,
        code_moves: bool,
    ) -> bool {
        code_moves && reloc::difference(kind).is_some()
    }

    /// The same for a `.uleb128`, which has no fixed width for a linker to
    /// add into and so is set outright. The value this file computed stays in
    /// the field, in as many bytes as it needs, which is what both references
    /// leave there.
    fn uleb128_difference_relocs(
        &self,
        _symbols_in: &crate::section::SectionFlags,
        code_moves: bool,
    ) -> Option<(u32, u32)> {
        code_moves.then_some((reloc::SUB_ULEB128, reloc::SET_ULEB128))
    }

    fn refuses_signed_leb128_difference(&self) -> bool {
        true
    }

    fn moves_code(&self, kind: &crate::section::FixupKind) -> bool {
        reloc::moves_code(kind)
    }

    fn cfa_advance_field(&self, size: u8, bits: u8) -> Option<crate::section::FixupKind> {
        encode::kind_cfa_advance(size, bits)
    }

    fn modifier_reloc(&self, name: &str, size: u8, pcrel: bool) -> Option<u32> {
        // `call foo@plt` is accepted for compatibility; it only renames the
        // relocation on the `auipc`/`jalr` pair.
        (name == "plt" && size == 8 && pcrel).then_some(reloc::CALL_PLT)
    }

    /// A static image has no PLT, so `call foo@plt` calls `foo`.
    fn flat_modifier(&self, name: &str) -> FlatModifier {
        if name == "plt" {
            FlatModifier::Plain
        } else {
            FlatModifier::LinkerOnly
        }
    }

    /// llvm-mc's conventions, as for every RISC-V encoding.
    ///
    /// Without linker relaxation, which rsasm does not do, llvm-mc knows
    /// every distance and writes plain address advances. With it (`-mattr=+relax`)
    /// it writes each one as a `R_RISCV_ADD`/`R_RISCV_SUB` pair for the linker
    /// to fix up, as GNU as does even with `-mno-relax`.
    fn dwarf(&self, _state: &ArchState, _format: crate::output::Format) -> DwarfTarget {
        let wide = self.initial.bits == 64;
        DwarfTarget {
            cfi: Some(CfiTarget {
                data_align: if wide { -8 } else { -4 },
                ra_column: 1,
                initial: vec![cfi::Insn::DefCfa(2, 0)],
                fde_encoding: 0x1b,
                eh_frame_align: if wide { 8 } else { 4 },
                cie_version: 1,
            }),
            ..DwarfTarget::lines_only(Flavor::Llvm, 1)
        }
    }

    /// The psABI DWARF numbering: integer registers 0-31 and floating-point
    /// registers 32-63, under their numbers or ABI names.
    fn dwarf_register(
        &self,
        _state: &ArchState,
        _format: crate::output::Format,
        name: &str,
    ) -> Option<u32> {
        const ABI: [&str; 32] = [
            "zero", "ra", "sp", "gp", "tp", "t0", "t1", "t2", "s0", "s1", "a0", "a1", "a2", "a3",
            "a4", "a5", "a6", "a7", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11",
            "t3", "t4", "t5", "t6",
        ];
        const FABI: [&str; 32] = [
            "ft0", "ft1", "ft2", "ft3", "ft4", "ft5", "ft6", "ft7", "fs0", "fs1", "fa0", "fa1",
            "fa2", "fa3", "fa4", "fa5", "fa6", "fa7", "fs2", "fs3", "fs4", "fs5", "fs6", "fs7",
            "fs8", "fs9", "fs10", "fs11", "ft8", "ft9", "ft10", "ft11",
        ];
        if name == "fp" {
            return Some(8);
        }
        if let Some(i) = ABI.iter().position(|r| *r == name) {
            return Some(i as u32);
        }
        if let Some(i) = FABI.iter().position(|r| *r == name) {
            return Some(32 + i as u32);
        }
        numbered_register(name, "x", 31)
            .or_else(|| numbered_register(name, "f", 31).map(|n| 32 + n))
            .or_else(|| numbered_register(name, "v", 31).map(|n| 96 + n))
    }

    fn nop_fill(&self, _state: &ArchState, len: u64) -> Vec<u8> {
        encode::nop_bytes(len as usize)
    }

    fn assemble(&self, cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        if cx.state.used & isa::STARTED == 0 {
            isa::start(cx.state);
            csr::validate_version(cx, req.span)?;
        }
        let mnemonic = cx.name(req.mnemonic).to_ascii_lowercase();
        let rvc = rvc_enabled(cx.state);
        let cur = req.cursor();
        let relax = relax_enabled(cx.state);
        let mut a = Asm::new(cx, self.initial.bits, rvc, relax, req.span);

        if mnemonic == ".insn" {
            return raw::assemble(a, cur);
        }
        let ops = Operands::parse(&cur, req.span);
        if let Some(short) = mnemonic.strip_prefix("c.") {
            compress::explicit::encode(&mut a, short, &ops)?;
            return Some(a.finish());
        }
        if let Some(short) = mnemonic.strip_prefix("cm.") {
            compress::macros::encode(&mut a, short, &ops)?;
            return Some(a.finish());
        }
        if mnemonic.starts_with('v') {
            vector::encode(&mut a, &mnemonic, &ops)?;
            return Some(a.finish());
        }
        match pseudo::expand(&mut a, &mnemonic, &ops) {
            Handled::Done => return Some(a.finish()),
            Handled::Failed => return None,
            Handled::No => {}
        }

        let (base, ordering) = split_ordering(&mnemonic, self.initial.bits);
        // A three-operand mnemonic whose last operand is not a register is
        // the immediate form: `and a0, a1, 4` is `andi`, `csrrs a0, frm, 3`
        // is `csrrsi` (see `insn::immediate_alias`).
        let base = match insn::immediate_alias(base) {
            Some(alias) if ops.len() == 3 && !ops.is_reg(a.cx, 2) => alias,
            _ => base,
        };
        let Some(def) = insn::lookup(base, self.initial.bits) else {
            a.error(
                req.mnemonic_span,
                format!("unknown instruction `{mnemonic}`"),
            );
            return None;
        };
        a.encode_def(def, base, &ops, ordering)?;
        Some(a.finish())
    }

    fn directive(&self, cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> bool {
        if name == ".attribute" {
            attribute(cx, cur);
            return true;
        }
        if name != ".option" {
            return false;
        }
        let tok = cur.advance();
        let TokKind::Ident(n) = tok.kind else {
            cx.error(tok.span, "`.option` needs a name");
            cur.set_pos(cur.all().len());
            return true;
        };
        let mut word = cx.name(n).to_ascii_lowercase();
        // GNU spells the CSR options with hyphens, which are separate tokens.
        if matches!(word.as_str(), "csr" | "no") {
            while cur.check_punct(Punct::Minus) {
                let Some(suffix) = cur.nth(1).ident() else {
                    break;
                };
                cur.advance();
                cur.advance();
                word.push('-');
                word.push_str(&cx.name(suffix).to_ascii_lowercase());
            }
        }
        if word == "arch" {
            if let Err(msg) = isa::option(cx, cur) {
                cx.error(tok.span, msg);
                cur.set_pos(cur.all().len());
            }
            return true;
        }
        if !cur.at_end() {
            cx.error(
                cur.remaining_span(),
                format!("unexpected operand after `.option {word}`"),
            );
            cur.set_pos(cur.all().len());
            return true;
        }
        match word.as_str() {
            "rvc" | "norvc" => {
                if let Err(msg) = isa::rvc(cx.state, word == "rvc") {
                    cx.error(tok.span, msg);
                }
            }
            "csr-check" | "no-csr-check" => {
                self.select_flag(cx.state, TargetFlag::CsrCheck(word == "csr-check"));
            }
            "pic" | "nopic" => {
                self.select_flag(cx.state, TargetFlag::Pic(word == "pic"));
            }
            "relax" | "norelax" => {
                self.select_flag(cx.state, TargetFlag::Relax(word == "relax"));
            }
            // The shared processor stack owns the option words. Track
            // depth for the RISC-V diagnostic on an unmatched pop.
            "push" => {
                cx.state.features += 1;
                cx.requests.push(Request::PushCpu(usize::MAX));
            }
            "pop" if cx.state.features == 0 => {
                cx.error(tok.span, "`.option pop` with no `.option push`");
            }
            "pop" => {
                cx.state.features -= 1;
                cx.requests.push(Request::PopCpu);
            }
            _ => cx.error(tok.span, format!("unknown `.option {word}`")),
        }
        true
    }
}

/// `Tag_RISCV_arch`, the ISA string.
const TAG_ARCH: u32 = 5;

/// The names `.attribute` takes for a tag, and the tag each names, from GNU
/// as's own table (`riscv_convert_symbolic_attribute` in `tc-riscv.c`) with
/// the numbers `include/elf/riscv.h` gives them. Each is also spelled with a
/// `Tag_RISCV_` prefix there, which is stripped before the lookup.
const TAG_NAMES: &[(&str, u32)] = &[
    ("stack_align", 4),
    ("arch", TAG_ARCH),
    ("unaligned_access", 6),
    ("priv_spec", 8),
    ("priv_spec_minor", 10),
    ("priv_spec_revision", 12),
];

/// `.attribute <tag>, <value>`: the tag is a number or one of the names
/// above, and the value a number or, for `arch`, a string.
fn attribute(cx: &mut AsmCtx<'_>, cur: &mut Cursor<'_>) {
    let tok = cur.peek();
    let tag = match tok.kind {
        TokKind::Int(n) if n <= u64::from(u32::MAX) => {
            cur.advance();
            n as u32
        }
        TokKind::Ident(n) => {
            cur.advance();
            let word = cx.name(n).to_ascii_lowercase();
            let word = word.strip_prefix("tag_riscv_").unwrap_or(&word);
            match TAG_NAMES.iter().find(|&&(name, _)| name == word) {
                Some(&(_, tag)) => tag,
                None => {
                    cx.error(tok.span, format!("`.attribute` does not know `{word}`"));
                    cur.set_pos(cur.all().len());
                    return;
                }
            }
        }
        _ => {
            cx.error(tok.span, "`.attribute` expects a tag");
            cur.set_pos(cur.all().len());
            return;
        }
    };
    if !cur.peek().is_punct(crate::lexer::Punct::Comma) {
        let span = cur.peek().span;
        cx.error(span, "`.attribute` expects a comma and a value");
        cur.set_pos(cur.all().len());
        return;
    }
    cur.advance();
    let span = cur.peek().span;
    // Only the ISA string is a string; the rest are numbers, and GNU as
    // refuses the other spelling for either.
    let wants_string = tag == TAG_ARCH;
    let value = match cur.peek().kind {
        TokKind::Int(n) if !wants_string => {
            cur.advance();
            if !cur.at_end() {
                cx.error(
                    cur.remaining_span(),
                    "unexpected operand after RISC-V attribute",
                );
                cur.set_pos(cur.all().len());
                return;
            }
            if matches!(tag, 8 | 10 | 12)
                && let Err(msg) = csr::set_version(cx.state, tag, n)
            {
                cx.error(span, msg);
                return;
            }
            crate::arch::AttrValue::Int(n)
        }
        TokKind::Str(i) if wants_string => {
            cur.advance();
            if !cur.at_end() {
                cx.error(
                    cur.remaining_span(),
                    "unexpected operand after RISC-V ISA string",
                );
                cur.set_pos(cur.all().len());
                return;
            }
            if cx.state.used & isa::STARTED != 0 {
                cx.error(
                    span,
                    "the RISC-V ISA attribute must precede all instructions",
                );
                return;
            }
            let text = String::from_utf8_lossy(cx.pool.get(i));
            let isa = match Isa::parse(&text, cx.state.bits) {
                Ok(isa) => isa,
                Err(msg) => {
                    cx.error(span, msg);
                    return;
                }
            };
            isa.select(cx.state, false);
            crate::arch::AttrValue::Str(isa.canonical(cx.state.bits))
        }
        _ if wants_string => {
            cx.error(span, format!("`.attribute` tag {tag} takes a string"));
            cur.set_pos(cur.all().len());
            return;
        }
        _ => {
            cx.error(span, format!("`.attribute` tag {tag} takes a number"));
            cur.set_pos(cur.all().len());
            return;
        }
    };
    cx.requests.push(crate::arch::Request::Attribute {
        vendor: "riscv",
        tag,
        value,
    });
}

/// Splits the `.aq` / `.rl` ordering suffix off an atomic mnemonic.
///
/// The suffix is part of the mnemonic rather than an operand, and it sets two
/// bits that sit immediately below the `funct5` already in the base word.
fn split_ordering(mnemonic: &str, xlen: u8) -> (&str, u32) {
    for (suffix, bits) in [(".aqrl", 3u32), (".aq", 2), (".rl", 1)] {
        if let Some(base) = mnemonic.strip_suffix(suffix)
            && insn::lookup(base, xlen).is_some_and(|d| {
                matches!(d.kind, Kind::Amo | Kind::AmoLoad) && d.extension != Some(Ext::Zalasr)
            })
        {
            return (base, bits << 25);
        }
    }
    (mnemonic, 0)
}
