//! MIPS, 32- and 64-bit, big and little endian. `EM_MIPS`.
//!
//! The ABI decides both register and address widths. o32 uses 32 bits for
//! both and n64 uses 64 bits for both. n32 uses 64-bit registers with
//! 32-bit pointers in an ELF32 object. Each ABI supports both byte orders.
//!
//! **Delay slots are the programmer's problem.** GNU as defaults to
//! `.set reorder`, in which the assembler may move an instruction into the
//! slot after a branch or insert a `nop` there. This backend behaves as
//! `.set noreorder` always: it emits exactly the instructions written, in the
//! order written. The one exception is inside a `jal` macro that must
//! reload $gp after the call. The expansion contains its own delay slot.

pub(crate) mod abi;
pub mod encode;
pub(crate) mod gp;
pub mod insn;
mod isa;
pub mod operand;
mod pic;
pub(crate) mod procedure;
pub mod pseudo;
pub mod reg;
pub mod reloc;

use crate::arch::{ArchState, Architecture, AsmCtx, Endian, InsnRequest, Syntax};
use crate::cursor::Cursor;
use crate::dwarf::{CfiTarget, DwarfTarget, Flavor, cfi, numbered_register};
use crate::section::Variant;
use encode::Args;
use operand::{Operand, OperandParser};

pub const NAMES: &[&str] = &[
    "mips",
    "mipsel",
    "mipsn32",
    "mipsn32el",
    "mips64",
    "mips64el",
];

/// `ArchState::features` bit: the source has said `.set noreorder`, which
/// the header records as `EF_MIPS_NOREORDER`.
const FEATURE_NOREORDER: u64 = 1;
/// `ArchState::features` bit: `.module fp=64`, a 64-bit floating-point file
/// on a 32-bit target.
pub(crate) const FEATURE_FP64: u64 = 2;
/// `ArchState::features` bit: `.module softfloat`, no floating-point unit.
pub(crate) const FEATURE_SOFTFLOAT: u64 = 4;
/// `ArchState::features` bit: `.module nooddspreg`, which gives up the odd
/// single-precision registers.
pub(crate) const FEATURE_NO_ODD_SPREG: u64 = 8;
/// `ArchState::features` bit: the file has said `.abicalls`, or the
/// `.option pic2` that means the same, so its code reaches everything
/// outside the object through the global offset table. It is what the
/// header's `EF_MIPS_PIC` records and what turns the `$gp` setup
/// directives on; see [`gp`].
pub(crate) const FEATURE_PIC: u64 = 16;
const FEATURE_NOAT: u64 = 32;
const FEATURE_FPXX: u64 = 64;
const FEATURE_SINGLE_FLOAT: u64 = 128;
// Bits 8..16 store an explicit Tag_GNU_MIPS_ABI_FP, see `abi`.

#[derive(Clone, Copy, PartialEq, Eq)]
enum Abi {
    O32,
    N32,
    N64,
}

pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    use Abi::*;
    let (canonical, endian, abi) = match name {
        "mips" | "mips32" => ("mips", Endian::Big, O32),
        "mipsel" | "mips32el" | "mipsle" => ("mipsel", Endian::Little, O32),
        "mipsn32" | "mips64n32" => ("mipsn32", Endian::Big, N32),
        "mipsn32el" | "mips64eln32" | "mips64n32el" => ("mipsn32el", Endian::Little, N32),
        "mips64" => ("mips64", Endian::Big, N64),
        "mips64el" | "mips64le" => ("mips64el", Endian::Little, N64),
        _ => return None,
    };
    Some(Box::new(Mips {
        name: canonical,
        endian,
        abi,
    }))
}

pub struct Mips {
    name: &'static str,
    endian: Endian,
    abi: Abi,
}

impl crate::arch::sealed::Sealed for Mips {}

impl Architecture for Mips {
    fn name(&self) -> &'static str {
        self.name
    }

    fn aliases(&self) -> &'static [&'static str] {
        &[
            "mips32",
            "mips32el",
            "mipsle",
            "mips64le",
            "mips64n32",
            "mips64eln32",
            "mips64n32el",
        ]
    }

    fn endian(&self) -> Endian {
        self.endian
    }

    fn pointer_bytes(&self, _state: &ArchState) -> u8 {
        if self.abi == Abi::N64 { 8 } else { 4 }
    }

    fn initial_state(&self) -> ArchState {
        ArchState {
            bits: if self.abi == Abi::O32 { 32 } else { 64 },
            syntax: Syntax::Att,
            features: 0,
            cpu_features: [0; 3],
            intel_register_prefix: false,
            used: 0,
            private: 0,
        }
    }

    fn select_option(
        &self,
        state: &mut ArchState,
        option: crate::arch::CpuOption,
        name: &str,
    ) -> Result<(), String> {
        let name = name.to_ascii_lowercase();
        match option {
            crate::arch::CpuOption::Arch | crate::arch::CpuOption::Cpu
                if isa::Isa::parse(&name).is_some() =>
            {
                isa::option(state, &name, true)
            }
            crate::arch::CpuOption::Fpu
                if matches!(
                    name.as_str(),
                    "softfloat"
                        | "hardfloat"
                        | "singlefloat"
                        | "doublefloat"
                        | "fp=32"
                        | "fp=64"
                        | "fp=xx"
                        | "oddspreg"
                        | "nooddspreg"
                ) =>
            {
                isa::option(state, &name, true)
            }
            _ => Err(format!("unknown MIPS option `{}{name}`", option.flag())),
        }
    }

    fn select_flag(&self, state: &mut ArchState, flag: crate::arch::TargetFlag) -> bool {
        let crate::arch::TargetFlag::Pic(enabled) = flag else {
            return false;
        };
        if enabled {
            state.features |= FEATURE_PIC;
        } else {
            state.features &= !FEATURE_PIC;
        }
        true
    }

    fn supports_syntax(&self, syntax: Syntax) -> bool {
        // MIPS assembly has only ever had one operand order.
        syntax == Syntax::Att
    }

    fn tune_lexer(&self, cfg: &mut crate::lexer::LexConfig) {
        // o32 compilers use $BB0_1, $tmp0 and $func_begin0 as symbols.
        // Only an instruction operand can tell these from register names.
        cfg.dollar_starts_ident = true;
    }

    fn elf_machine(&self) -> u16 {
        8 // EM_MIPS
    }

    /// `.reginfo` (or, on n64, `.MIPS.options`) and `.MIPS.abiflags`, which
    /// llvm-mc writes into every MIPS object; see [`abi`].
    fn elf_attributes(&self, state: &ArchState) -> Vec<crate::arch::AttrSection> {
        abi::sections(self.abi, self.endian, state)
    }

    /// What llvm-mc writes for the default CPUs: MIPS32 with the o32 ABI and
    /// `EF_MIPS_CPIC`, or MIPS64 (n64 has no ABI bits) with `EF_MIPS_CPIC`,
    /// plus `EF_MIPS_NOREORDER` once the source has said `.set noreorder`
    /// and `EF_MIPS_PIC` once it has said `.abicalls`. Both references add
    /// the last two the same way, and both read the state at the end of the
    /// file, so an `.abicalls` taken back by a later `.option pic0` leaves
    /// `EF_MIPS_CPIC` alone.
    fn elf_flags(&self, state: &ArchState) -> u32 {
        let base = match self.abi {
            Abi::O32 => 0x1004,
            Abi::N32 => 0x24, // EF_MIPS_ABI2
            Abi::N64 => 0x4,
        };
        let noreorder = u32::from(state.features & FEATURE_NOREORDER != 0);
        let pic = 2 * u32::from(state.features & FEATURE_PIC != 0);
        base | noreorder | pic | isa::Isa::file(state).elf_flags(state)
    }

    fn align_is_log2(&self) -> bool {
        true
    }

    /// An o32 linker cannot recover a mergeable entry's full section
    /// offset from a `LO16` alone. Keep the label on both halves, including
    /// any local `GOT16` that the low part completes. n32 and n64 carry
    /// complete addends in each RELA entry.
    fn keeps_merge_reloc_symbol(&self, reloc: u32) -> bool {
        self.abi == Abi::O32
            && matches!(
                reloc,
                reloc::LO16
                    | reloc::HI16
                    | reloc::GOT16
                    | reloc::TLS_DTPREL_HI16
                    | reloc::TLS_DTPREL_LO16
                    | reloc::TLS_TPREL_HI16
                    | reloc::TLS_TPREL_LO16
            )
    }

    /// `R_MIPS_GOT16` against a local symbol names the GOT entry for the
    /// symbol's *page*, which a `%lo` of the same address completes, and
    /// BFD installs its `REL` addend the way it installs a `%hi`: shifted
    /// down by sixteen and biased by 0x8000, so that adding the
    /// sign-extended low half gets back to the address. Against a global
    /// symbol the entry is the symbol's own and the addend goes in plainly.
    /// The carry wraps in the o32 address space. Leave an out-of-range
    /// addend intact for the field's overflow check.
    fn rel_field(&self, reloc: u32, addend: i64, _symbol_value: i64, local: bool) -> i64 {
        if reloc == reloc::GOT16 && local && (i32::MIN as i64..=u32::MAX as i64).contains(&addend) {
            i64::from((addend as i32).wrapping_add(0x8000) >> 16)
        } else {
            addend
        }
    }

    /// llvm-mc, the reference, aligns `.text`, `.data` and `.bss` to 16
    /// bytes, as GNU as does for MIPS outside ELF; for ELF, GNU as aligns
    /// only `.text`, and to 4.
    fn section_align(
        &self,
        _state: &ArchState,
        name: &str,
        _flags: &crate::section::SectionFlags,
    ) -> u64 {
        match name {
            ".text" | ".data" | ".bss" => 16,
            _ => 1,
        }
    }

    fn word_bytes(&self) -> u8 {
        4
    }

    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        if pcrel {
            reloc::pcrel(size)
        } else {
            reloc::abs(size)
        }
    }

    /// llvm-mc's conventions, as for every MIPS encoding. Its FDE addresses
    /// are absolute, a pointer's width, where other targets measure them from
    /// the field.
    fn dwarf(&self, _state: &ArchState, _format: crate::output::Format) -> DwarfTarget {
        let wide = self.abi == Abi::N64;
        DwarfTarget {
            cfi: Some(CfiTarget {
                data_align: if wide { -8 } else { -4 },
                ra_column: 31,
                initial: vec![cfi::Insn::DefCfaRegister(29)],
                // DW_EH_PE_sdata8 or DW_EH_PE_sdata4.
                fde_encoding: if wide { 0x0c } else { 0x0b },
                eh_frame_align: if wide { 8 } else { 4 },
                cie_version: 1,
            }),
            private_prefix: if self.abi != Abi::O32 { ".L" } else { "$" },
            ..DwarfTarget::lines_only(Flavor::Llvm, 1)
        }
    }

    /// DWARF numbers MIPS registers by their number, so this is the `$`
    /// syntax's own lookup: `$31`, the O32 names, and for a 64-bit target
    /// the N64 names llvm-mc also takes (`$a4`-`$a7`, and `$t4`-`$t7` for
    /// 12-15 as well as `$t0`-`$t3`).
    fn dwarf_register(
        &self,
        _state: &ArchState,
        _format: crate::output::Format,
        name: &str,
    ) -> Option<u32> {
        let name = name.strip_prefix('$')?;
        if let Some(n) = numbered_register(name, "", 31) {
            return Some(n);
        }
        reg::abi_name(name, self.abi != Abi::O32)
            .filter(|r| r.is_gpr())
            .map(|r| u32::from(r.num))
    }

    /// MIPS `nop` is `sll $zero, $zero, 0`, whose encoding is the all-zero
    /// word. Zero fill therefore *is* nop fill here, which is why this looks
    /// like the unimplemented default and is not.
    fn nop_fill(&self, _state: &ArchState, len: u64) -> Vec<u8> {
        vec![0; len as usize]
    }

    /// `.set <option>`.
    ///
    /// rsasm assembles exactly what is written: it never moves an instruction
    /// into a delay slot and never inserts a `nop` after a branch. That is
    /// `.set noreorder`, so that option is accepted; all it changes is the
    /// header's `EF_MIPS_NOREORDER`, which both references set once a file
    /// has said it.
    ///
    /// Compilers restore `.set reorder` between functions. An instruction
    /// in that mode is refused because the assembler would fill its delay slot,
    /// so in `beq a, b, x` / `addiu t, t, 1` the `addiu` runs only when the
    /// branch falls through. Under `noreorder` that same `addiu` *is* the
    /// delay slot and runs on both paths. Accepting `reorder` while behaving
    /// as `noreorder` would assemble a different program without a word.
    fn directive(&self, cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> bool {
        match name {
            ".set" | ".module" | ".nan" => isa::directive(cx, name, cur),
            _ => self.pic_directive(cx, name, cur, cur.peek().span),
        }
    }

    fn assemble(&self, cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        if cx.state.cpu_features[2] != 0 {
            cx.error(req.span, "instruction under `.set reorder`: rsasm never fills delay slots, so write the delay slots explicitly and use `.set noreorder`");
            return None;
        }
        let variants = self.instruction(cx, req)?;
        cx.state.features |= isa::MODULE_CLOSED;
        if cx.state.cpu_features[0] & isa::NOMACRO != 0
            && variants.iter().all(|v| v.bytes.len() > 4)
        {
            cx.diags.warning(
                req.span,
                "macro instruction expanded into multiple instructions",
            );
        }
        Some(variants)
    }
}

impl Mips {
    fn instruction(&self, cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        let isa = isa::Isa::active(cx.state);
        let mnemonic = cx.name(req.mnemonic).to_ascii_lowercase();

        let cur = req.cursor();
        let pieces = cur.split_commas();
        let mut ops: Vec<Operand> = Vec::with_capacity(pieces.len());
        for piece in &pieces {
            let mut p = OperandParser { cx };
            ops.push(p.parse_all(piece, req.span)?);
        }

        let args = Args {
            mnemonic: &mnemonic,
            ops: &ops,
            span: req.span,
        };

        if matches!(mnemonic.as_str(), "j" | "jal")
            && ops.first().is_some_and(|op| op.gpr().is_some())
        {
            return self.jump_register(cx, &args);
        }
        if matches!(mnemonic.as_str(), "la" | "dla") {
            return self.load_address(cx, &args);
        }
        if cx.state.features & FEATURE_PIC != 0 {
            match mnemonic.as_str() {
                "jal" => return self.pic_call(cx, &args),
                "j" => return self.pic_jump(cx, &args),
                _ => {}
            }
        }

        // Macros are tried first: `b` and `move` are not real opcodes, so
        // there is nothing in the table for them to shadow.
        if pseudo::is_pseudo(&mnemonic) {
            if matches!(mnemonic.as_str(), "beqzl" | "bnezl") && (isa.level == 1 || isa.rev == 6) {
                cx.error(
                    req.mnemonic_span,
                    "the selected MIPS ISA has no likely branches",
                );
                return None;
            }
            return pseudo::expand(cx, &mnemonic, &args, self.endian, isa.wide()).map(|v| vec![v]);
        }

        let Some(def) = insn::selected(&mnemonic, isa) else {
            cx.error(
                req.mnemonic_span,
                format!("unknown instruction `{mnemonic}`"),
            );
            return None;
        };
        isa.supports(cx, &args, &def)?;
        // MIPS32r2 added floating-point conversions to and from long
        // integers. They do not require a 64-bit general register.
        let wide = isa.wide() || (def.form == insn::Form::FdFs && isa.rev >= 2);
        encode::encode(cx, &def, &args, self.endian, wide).map(|v| vec![v])
    }
}
