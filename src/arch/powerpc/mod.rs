//! PowerPC, 32- and 64-bit, big and little endian. `EM_PPC` / `EM_PPC64`.
//!
//! Processor profiles share the generic `powerpc` (32-bit big endian),
//! `powerpc64` (64-bit big endian) and `powerpc64le` object formats. VLE
//! adds short and long encodings in 32-bit big-endian sections. POWER10
//! prefixed instructions are pairs of 32-bit words in target byte order.
//!
//! Two things about PowerPC assembly shape the code here. First, register
//! operands are conventionally bare numbers: nothing in `add 3, 4, 5` says
//! which `3` is a register, so operands are parsed without classification and
//! read as whatever field the instruction form asks for (see
//! [`operand`]). Second, a large fraction of real PowerPC assembly is written
//! in extended mnemonics — `li`, `mr`, `slwi`, `beq` — that are aliases for
//! awkward base instructions. Those are table entries in their own right
//! rather than a rewriting pass, so a bad operand is reported against the
//! mnemonic the programmer actually wrote.

mod apu;
mod classic;
mod classic_table;
pub mod encode;
pub mod insn;
pub mod operand;
pub mod reg;
pub mod reloc;
pub mod vector;

use crate::arch::{
    ArchState, Architecture, AsmCtx, CpuOption, Endian, FlatModifier, InsnRequest, ModifierSymbols,
    Request, Syntax,
};
use crate::dwarf::{CfiTarget, DwarfTarget, Flavor, cfi, numbered_register};
use crate::lexer::Punct;
use crate::section::Variant;

/// NXP VLEPIM section 2.1. Each code section has its own encoding.
const SHF_PPC_VLE: u64 = 0x1000_0000;

pub const NAMES: &[&str] = &[
    "powerpc",
    "powerpc64",
    "powerpc64le",
    "power",
    "power2",
    "ppc403",
    "ppc405",
    "ppc440",
    "ppc460",
    "ppc601",
    "ppc603",
    "ppc604",
    "ppc620",
    "ppc750",
    "ppc750cl",
    "ppc7400",
    "ppc7450",
    "ppc860",
    "booke",
    "e300",
    "e500",
    "e500mc",
    "ppcvle",
];

pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let mut profile = 0;
    let target = match name {
        "powerpc" | "ppc" | "powerpc32" | "ppc32" => Target::Ppc32,
        "powerpc64" | "ppc64" => Target::Ppc64,
        "powerpc64le" | "ppc64le" | "powerpcle" => Target::Ppc64Le,
        _ => {
            if !(name.starts_with("ppc")
                || name.starts_with("power")
                || matches!(
                    name,
                    "pwr"
                        | "pwr2"
                        | "pwrx"
                        | "booke"
                        | "book-e"
                        | "e300"
                        | "e500"
                        | "e500mc"
                        | "vle"
                ))
            {
                return None;
            }
            profile = classic::profile(name)?;
            if Some(profile) == classic::profile("620") {
                Target::Ppc64
            } else {
                Target::Ppc32
            }
        }
    };
    Some(Box::new(PowerPc { target, profile }))
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Target {
    Ppc32,
    Ppc64,
    Ppc64Le,
}

pub struct PowerPc {
    target: Target,
    profile: u32,
}

impl PowerPc {
    fn bits(&self) -> u8 {
        match self.target {
            Target::Ppc32 => 32,
            _ => 64,
        }
    }
}

impl crate::arch::sealed::Sealed for PowerPc {}

impl Architecture for PowerPc {
    fn name(&self) -> &'static str {
        match self.target {
            Target::Ppc32 => "powerpc",
            Target::Ppc64 => "powerpc64",
            Target::Ppc64Le => "powerpc64le",
        }
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["ppc", "ppc32", "ppc64", "ppc64le", "powerpc32", "powerpcle"]
    }

    fn endian(&self) -> Endian {
        match self.target {
            Target::Ppc64Le => Endian::Little,
            _ => Endian::Big,
        }
    }

    fn pointer_bytes(&self, state: &ArchState) -> u8 {
        state.bits / 8
    }

    fn initial_state(&self) -> ArchState {
        ArchState {
            bits: self.bits(),
            syntax: Syntax::Att,
            features: 0,
            cpu_features: [u64::from(self.profile), 0, 0],
            intel_register_prefix: false,
            used: 0,
            private: 0,
        }
    }

    fn selects_cpu(&self, state: &mut ArchState, name: &str, _cpu: bool) -> Result<bool, String> {
        let Some(profile) = classic::profile(name) else {
            return Ok(false);
        };
        if Some(profile) == classic::profile("620") && self.bits() == 32 {
            return Err("select -a ppc620 for 64-bit PowerPC 620 code".into());
        }
        if Some(profile) == classic::profile("vle") && self.bits() != 32 {
            return Err("VLE needs a 32-bit PowerPC target".into());
        }
        state.cpu_features[0] = u64::from(profile);
        Ok(true)
    }

    fn select_option(
        &self,
        state: &mut ArchState,
        opt: CpuOption,
        name: &str,
    ) -> Result<(), String> {
        if opt == CpuOption::Fpu {
            return Err("PowerPC floating-point support follows the selected CPU".into());
        }
        if !self.selects_cpu(state, &name.to_ascii_lowercase(), true)? {
            return Err(format!("unknown PowerPC CPU `{name}`"));
        }
        Ok(())
    }

    fn directive(
        &self,
        cx: &mut AsmCtx<'_>,
        name: &str,
        cur: &mut crate::cursor::Cursor<'_>,
    ) -> bool {
        use crate::lexer::TokKind;
        if name != ".machine" {
            return false;
        }
        let token = cur.advance();
        let model = match token.kind {
            TokKind::Ident(n) => cx.name(n).to_string(),
            TokKind::Str(n) => String::from_utf8_lossy(cx.pool.get(n)).into_owned(),
            TokKind::Int(n) => n.to_string(),
            _ => {
                cx.error(token.span, "expected a PowerPC CPU name");
                return true;
            }
        };
        if !cur.at_end() {
            cx.error(cur.remaining_span(), "unexpected tokens after CPU name");
        } else if model.eq_ignore_ascii_case("push") {
            // GNU as gives each assembly up to 100 saved processor choices.
            cx.requests.push(Request::PushCpu(100));
        } else if model.eq_ignore_ascii_case("pop") {
            cx.requests.push(Request::PopCpu);
        } else if let Err(e) = self.select_option(cx.state, CpuOption::Cpu, &model) {
            cx.error(token.span, e);
        }
        true
    }

    /// PowerPC has one operand syntax. Refusing Intel here keeps an
    /// `.intel_syntax` left over from an x86 section from carrying across a
    /// `.arch` switch.
    fn supports_syntax(&self, syntax: Syntax) -> bool {
        syntax == Syntax::Att
    }

    fn elf_machine(&self) -> u16 {
        match self.target {
            Target::Ppc32 => 20, // EM_PPC
            _ => 21,             // EM_PPC64
        }
    }

    fn elf_section_flags(&self, letters: &str) -> u64 {
        if self.bits() == 32 && letters.contains('v') {
            SHF_PPC_VLE
        } else {
            0
        }
    }

    fn elf_attributes(&self, state: &ArchState) -> Vec<crate::arch::AttrSection> {
        apu::attributes(state)
    }

    fn align_is_log2(&self) -> bool {
        true
    }

    /// `ppc_elf_lcomm`: an alignment of 8 unless the third operand gives
    /// another, and no symbol type. llvm-mc reads the operand too, but packs
    /// `.bss` without one and types the symbol `STT_OBJECT`.
    fn local_common(&self) -> crate::arch::LocalCommon {
        crate::arch::LocalCommon {
            align: |_| 8,
            takes_align: true,
            ty: crate::symbol::SymType::NoType,
        }
    }

    /// llvm-mc, the reference, aligns `.text` to 4 bytes; GNU as leaves it
    /// at 1.
    fn section_align(
        &self,
        state: &ArchState,
        name: &str,
        flags: &crate::section::SectionFlags,
    ) -> u64 {
        if flags.exec && classic::selected(state) == Some("vle") {
            2
        } else if name == ".text" {
            4
        } else {
            1
        }
    }

    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        reloc::data(size, pcrel, self.bits() == 64)
    }

    fn pcrel_reloc(&self, reloc: u32, size: u8) -> Option<u32> {
        use reloc::*;
        match reloc {
            ADDR16 => Some(REL16),
            ADDR16_LO => Some(REL16_LO),
            ADDR16_HI => Some(REL16_HI),
            ADDR16_HA => Some(REL16_HA),
            ADDR16_HIGH..=ADDR16_HIGHA if self.bits() == 64 => Some(240 + reloc - ADDR16_HIGH),
            ADDR16_HIGHER..=ADDR16_HIGHESTA if self.bits() == 64 => {
                Some(242 + reloc - ADDR16_HIGHER)
            }
            _ if self.data_reloc(size, false) == Some(reloc) => self.data_reloc(size, true),
            _ => None,
        }
    }

    fn defers_to_linker(&self, r: &crate::arch::SameSectionRef<'_>) -> bool {
        // Even a local branch may need the ELFv2 local entry point.
        r.binding != crate::symbol::Binding::Local
            || (self.bits() == 64
                && r.target_flags & 0xe0 != 0
                && matches!(r.reloc, reloc::REL24 | reloc::REL14))
    }

    fn keeps_reloc_symbol(&self, flags: u8, _ty: crate::symbol::SymType) -> bool {
        self.bits() == 64 && flags & 0xe0 != 0
    }

    fn data_modifier_width(&self, name: &str, size: u8) -> u8 {
        match name {
            "dtpmod" | "tprel" | "dtprel" => size.min(self.bits() / 8),
            _ if self.modifier_symbols(name).tls => size.min(2),
            _ => size,
        }
    }

    fn modifier_reloc(&self, name: &str, size: u8, pcrel: bool) -> Option<u32> {
        let wide = self.bits() == 64;
        if wide && !pcrel && size == 8 && name == "localentry" {
            return Some(reloc::ADDR64_LOCAL);
        }
        if !pcrel && size == 2 && name.contains('@') {
            return encode::tls_halfword_reloc(name, wide);
        }
        reloc::tls_data(name, size, pcrel, wide)
    }

    /// An instruction's relocation is always the one its encoder chose, from
    /// the whole chain of modifiers and the form of the field; the core,
    /// which sees only the last modifier of a chain, would read the `@tprel`
    /// of `paddi 3, 13, x@tprel, 0` as the eight-byte data relocation.
    fn fixup_modifier_reloc(
        &self,
        _name: &str,
        _kind: &crate::section::FixupKind,
    ) -> crate::arch::FixupModifier {
        crate::arch::FixupModifier::Encoded
    }

    /// Every thread-local modifier makes its target `STT_TLS`, in both
    /// references, except the markers: GNU as leaves the symbol named in
    /// `add 3, 3, x@tls` or `bl __tls_get_addr(x@tlsgd)` as it was, where
    /// llvm-mc makes it thread-local too.
    fn modifier_symbols(&self, name: &str) -> ModifierSymbols {
        let mut parts = name.split('@');
        let first = parts.next().unwrap_or_default();
        let tls = match first {
            "tprel" | "dtprel" | "dtpmod" => true,
            "got" => matches!(parts.next(), Some("tprel" | "dtprel" | "tlsgd" | "tlsld")),
            _ => false,
        };
        ModifierSymbols {
            tls,
            names_target: name == "localentry",
            ..ModifierSymbols::default()
        }
    }

    /// `@pcrel` only says the field is relative to the instruction, which a
    /// flat image resolves as it would any PC-relative field, and a flat
    /// image has no PLT for `@plt` to go through or to keep `@local` out of,
    /// so both are the branch they are written on.
    fn flat_modifier(&self, name: &str) -> FlatModifier {
        match name {
            "pcrel" => FlatModifier::Plain,
            "plt" | "local" | "notoc" => FlatModifier::PcRelative,
            _ => FlatModifier::LinkerOnly,
        }
    }

    /// A file with VLE code can have halfword line and CFA advances.
    fn dwarf(&self, state: &ArchState, _format: crate::output::Format) -> DwarfTarget {
        let wide = self.bits() == 64;
        let vle = classic::selected(state) == Some("vle") || apu::Apu::Vle.used(state);
        DwarfTarget {
            cfi: Some(CfiTarget {
                data_align: if wide { -8 } else { -4 },
                ra_column: 65,
                initial: vec![cfi::Insn::DefCfa(1, 0)],
                fde_encoding: 0x1b,
                eh_frame_align: if wide { 8 } else { 4 },
                cie_version: 1,
            }),
            ..DwarfTarget::lines_only(Flavor::Llvm, if vle { 2 } else { 4 })
        }
    }

    /// The ELF ABI's DWARF numbering of the names llvm-mc accepts, with or
    /// without `%`: `r0`-`r31`, `f0`-`f31` from 32, `lr` 65, `ctr` 66,
    /// `cr0`-`cr7` from 68 and `v0`-`v31` from 77.
    fn dwarf_register(
        &self,
        _state: &ArchState,
        _format: crate::output::Format,
        name: &str,
    ) -> Option<u32> {
        let name = name.strip_prefix('%').unwrap_or(name);
        match name {
            "lr" => return Some(65),
            "ctr" => return Some(66),
            "xer" if self.bits() == 64 => return Some(76),
            "vrsave" => return Some(109),
            _ => {}
        }
        numbered_register(name, "r", 31)
            .or_else(|| numbered_register(name, "f", 31).map(|n| 32 + n))
            .or_else(|| numbered_register(name, "cr", 7).map(|n| 68 + n))
            .or_else(|| numbered_register(name, "v", 31).map(|n| 77 + n))
    }

    fn nop_fill(&self, state: &ArchState, len: u64) -> Vec<u8> {
        if classic::selected(state) == Some("vle") {
            let mut out = vec![0; len as usize];
            for word in out.rchunks_exact_mut(2) {
                word.copy_from_slice(&[0x44, 0]); // se_nop
            }
            out
        } else {
            encode::nop_bytes(self.endian(), len as usize)
        }
    }

    fn assemble(&self, cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        // A sign touching a branch mnemonic is a prediction suffix.
        // Whitespace leaves it on the operand as an ordinary unary sign.
        let mut cur = req.cursor();
        let head = cur.peek();
        let prediction = if !head.preceded_by_space
            && (head.is_punct(Punct::Plus) || head.is_punct(Punct::Minus))
            && cx.name(req.mnemonic).starts_with('b')
        {
            cur.advance();
            Some(head.is_punct(Punct::Plus))
        } else {
            None
        };

        let mut ops = operand::parse_list(cx, &cur)?;
        let mnemonic = cx.name(req.mnemonic);
        let Some(resolved) = classic::lookup(cx.state, mnemonic, ops.len()) else {
            let message = if let Some(model) = classic::selected(cx.state)
                && classic::known(mnemonic)
            {
                format!("`{mnemonic}` is not available on {model}")
            } else {
                format!("unknown instruction `{mnemonic}`")
            };
            cx.error(req.mnemonic_span, message);
            return None;
        };

        if resolved.def.flags & insn::P64 != 0 && cx.state.bits < 64 {
            cx.error(
                req.mnemonic_span,
                format!("`{mnemonic}` is a 64-bit instruction, but this is 32-bit code"),
            );
            return None;
        }

        // C function names such as f1 overlap bare FPR names. A direct
        // branch cannot use an FPR. Keep the source spelling (and reject
        // an explicit %f1) by checking the original token and its span.
        use insn::F;
        use operand::{OperandKind, Value};
        if matches!(
            resolved.def.ops.last(),
            Some(F::Rel24 | F::Abs24 | F::Rel14 | F::Abs14)
        ) && let Some(op) = ops.last_mut()
            && let OperandKind::Value(Value::Reg(r)) = op.kind
            && r.class == reg::RegClass::Fpr
            && let Some(tok) = cur.rest().last()
            && tok.span == op.span
            && let Some(name) = tok.ident()
        {
            let expr = cx.exprs.alloc(crate::expr::ExprKind::Sym(name), op.span);
            op.kind = OperandKind::Value(Value::Expr(expr));
        }

        let variant = encode::Encoder::new(cx, self.endian())
            .prediction(prediction)
            .encode(&resolved, &ops, req.span)?;
        if self.bits() == 32 {
            let section = &cx.sections[cx.section.0 as usize];
            let selected = classic::selected(cx.state);
            let vle = selected == Some("vle");
            let marked = section.elf_processor_flags & SHF_PPC_VLE != 0;
            if marked != vle && (marked || section.has_instructions) {
                cx.error(
                    req.mnemonic_span,
                    "place VLE and ordinary PowerPC code in separate sections",
                );
                return None;
            }
            if vle && !marked {
                cx.requests.push(Request::ElfProcessorFlags(SHF_PPC_VLE));
                cx.requests.push(Request::RecordAlign(2));
            }
            if let Some(apu) = resolved.def.apu
                && matches!(selected, Some("vle" | "e500" | "e500mc"))
            {
                apu.record(cx.state);
            }
        }
        // A prefixed instruction may not straddle a 64-byte boundary, where
        // the two words could land on different pages. Both references pad
        // one that would with a no-op in front, and give the section the
        // alignment that makes the rule mean the same after linking.
        if encode::prefixed(resolved.def) {
            cx.requests.push(Request::AlignCode {
                align: 64,
                max_skip: 4,
            });
            cx.requests.push(Request::RecordAlign(64));
        }
        Some(vec![variant])
    }
}

/// True if `name` is a register in this architecture.
#[allow(dead_code)]
pub fn is_register(name: &str) -> bool {
    reg::is_register(name)
}
