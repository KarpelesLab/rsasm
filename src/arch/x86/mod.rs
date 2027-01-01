//! The x86 / x86-64 backend.

mod aliases;
mod classic;
pub mod encode;
pub mod insn;
pub(crate) mod nops;
pub mod operand;
mod optimize;
pub(crate) mod option;
pub mod reg;
pub mod reloc;

use crate::arch::{
    ArchState, Architecture, AsmCtx, CpuOption, Endian, FlatModifier, InsnRequest, Syntax,
};
use crate::cursor::Cursor;
use crate::dwarf::{CfiTarget, DwarfTarget, Flavor, cfi, numbered_register};
use crate::expr::ExprRef;
use crate::lexer::{Punct, TokKind};
use crate::section::Variant;
use crate::source::Span;
use crate::symbol::Binding;
use encode::{Direction, Prefixes};
use insn::{ATT_ONLY, DEF64, Def, Enc, INTEL_ONLY, NO64, NOTACC, ONLY64, Op};
use operand::{Operand, OperandKind, OperandParser};
use reg::RegClass;

pub const NAMES: &[&str] = &[
    "x86-64", "x32", "i386", "i8086", "ia32", "8086", "80186", "80286", "80386", "80486", "i586",
    "i686",
];

pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let (bits, cpu) = match name {
        "x86-64" | "x86_64" | "amd64" | "x64" | "x32" => (64, 0),
        "i386" | "x86" | "ia32" | "ia-32" | "x86-32" => (32, 0),
        "i8086" | "16" | "x86-16" => (16, 0),
        _ => {
            let cpu = classic::model(name)?;
            (if cpu < classic::I386 { 16 } else { 32 }, cpu)
        }
    };
    Some(Box::new(X86 {
        bits,
        x32: name == "x32",
        cpu,
        att: Default::default(),
        intel: Default::default(),
        buffers: Default::default(),
    }))
}

pub struct X86 {
    /// Default operating mode, before any `.code16`/`.code32`/`.code64`.
    bits: u8,
    /// The x32 ABI uses long mode and AMD64 relocations in an ELF32 object.
    x32: bool,
    cpu: u64,
    att: super::Mnemonics<Option<Dispatch>>,
    intel: super::Mnemonics<Option<Dispatch>>,
    buffers: std::cell::Cell<Buffers>,
}

#[derive(Default)]
struct Buffers {
    ops: Vec<Operand>,
    matches: Vec<&'static Def>,
}

impl crate::arch::sealed::Sealed for X86 {}

impl Architecture for X86 {
    fn name(&self) -> &'static str {
        match self.bits {
            64 if self.x32 => "x32",
            64 => "x86-64",
            32 => "i386",
            _ => "i8086",
        }
    }

    fn aliases(&self) -> &'static [&'static str] {
        &[
            "x86_64",
            "amd64",
            "x64",
            "x86",
            "i486",
            "i186",
            "i286",
            "8088",
            "80188",
            "ia-32",
            "x86-16",
            "x86-32",
            "pentium",
            "pentiumpro",
        ]
    }

    fn endian(&self) -> Endian {
        Endian::Little
    }

    fn pointer_bytes(&self, state: &ArchState) -> u8 {
        if self.x32 { 4 } else { state.bits / 8 }
    }

    fn initial_state(&self) -> ArchState {
        let mut features = if self.x32 { X32 } else { 0 };
        if self.cpu == 0 {
            features |= HLE;
        }
        ArchState {
            bits: self.bits,
            syntax: Syntax::Att,
            features,
            cpu_features: [self.cpu, 0, 0],
            intel_register_prefix: false,
            used: 0,
            private: 0,
        }
    }

    fn selects_cpu(&self, state: &mut ArchState, name: &str, cpu: bool) -> Result<bool, String> {
        // The GNU generic profiles set the ISA without changing the code
        // mode or object format. A new profile resets extension overrides.
        if matches!(name, "generic32" | "generic64") {
            let level = match name {
                "generic32" if state.bits == 64 => {
                    return Err("generic32 does not support 64-bit code".into());
                }
                "generic32" => classic::GENERIC32,
                _ => classic::GENERIC64,
            };
            state.cpu_features = [level, 0, 0];
            state.features &= !HLE;
            return Ok(true);
        }
        // .arch i386 etc. already changes both object target and mode.
        // .cpu and the options constrain instruction selection in this target.
        if !cpu {
            if matches!(name, ".hle" | ".nohle") {
                if name == ".hle" {
                    state.features |= HLE;
                } else {
                    state.features &= !HLE;
                }
                return Ok(true);
            }
            if matches!(name, ".nop" | ".nonop") {
                state.cpu_features[1] = if name == ".nop" {
                    classic::NOP_ON
                } else {
                    classic::NOP_OFF
                };
                return Ok(true);
            }
            // GNU as requires an explicit enable for withdrawn extensions
            // such as AMX-TRANSPOSE. Unrestricted profiles already expose
            // these rows. An enable never widens a classic CPU profile.
            return Ok(state.cpu_features[0] == 0
                && matches!(
                    name,
                    ".amx_tile"
                        | ".amx_int8"
                        | ".amx_bf16"
                        | ".amx_fp16"
                        | ".amx_complex"
                        | ".amx_transpose"
                        | ".amx_tf32"
                        | ".amx_fp8"
                        | ".amx_movrs"
                        | ".amx_avx512"
                        | ".avx512_4fmaps"
                        | ".avx512_4vnniw"
                        | ".apx_f"
                        | ".user_msr"
                        | ".msr_imm"
                        | ".mpx"
                        | ".padlock"
                        | ".padlockrng2"
                        | ".padlockphe2"
                        | ".padlockxmodx"
                        | ".se1"
                        | ".vmx"
                        | ".vmfunc"
                        | ".ept"
                        | ".svme"
                        | ".snp"
                        | ".sev_es"
                        | ".invlpgb"
                        | ".tlbsync"
                        | ".tdx"
                        | ".rmpquery"
                        | ".rmpread"
                ));
        }
        let Some(level) = classic::model(name) else {
            return Ok(false);
        };
        state.cpu_features = [level, 0, 0];
        state.features &= !HLE;
        if level < classic::I386 {
            state.bits = 16;
        } else if state.bits == 64 {
            state.bits = 32;
        }
        Ok(true)
    }

    fn select_option(
        &self,
        state: &mut ArchState,
        opt: CpuOption,
        name: &str,
    ) -> Result<(), String> {
        if opt == CpuOption::Fpu {
            return Err("no separate x86 FPU selector".into());
        }
        // -march=+mpx leaves the current processor intact. An explicit
        // processor followed by +extensions resets its overrides first.
        let name = name.to_ascii_lowercase();
        let mut parts = name.split('+');
        let cpu = parts.next().unwrap_or_default();
        if (cpu.is_empty() && !name.starts_with('+'))
            || (!cpu.is_empty() && !self.selects_cpu(state, cpu, true)?)
        {
            return Err(format!("unknown x86 CPU `{cpu}`"));
        }
        for extension in parts {
            if opt != CpuOption::Arch
                || !self.selects_cpu(state, &format!(".{extension}"), false)?
            {
                return Err(format!("unsupported x86 extension `+{extension}`"));
            }
        }
        Ok(())
    }

    fn select_flag(&self, state: &mut ArchState, flag: crate::arch::TargetFlag) -> bool {
        use crate::arch::TargetFlag;
        match flag {
            TargetFlag::X86(flag) => flag.apply(state),
            TargetFlag::X86RelaxRelocations(true) => state.features &= !NO_RELAX_RELOCATIONS,
            TargetFlag::X86RelaxRelocations(false) => state.features |= NO_RELAX_RELOCATIONS,
            _ => return false,
        }
        true
    }

    fn supports_syntax(&self, _syntax: Syntax) -> bool {
        true
    }

    fn elf_machine(&self) -> u16 {
        match self.bits {
            64 => 62, // EM_X86_64
            _ => 3,   // EM_386
        }
    }

    fn pcrel_number_is_address(&self) -> bool {
        true
    }

    /// GNU as, the x86 reference, relocates a reference to a weak symbol in
    /// its own section, and one to a global symbol except from a jump it
    /// relaxes: `jmp global` and `jz global` are resolved, since without
    /// `-mshared` it takes a global symbol to stay where it is, but `call
    /// global`, `lea global(%rip)` and `jmp global@PLT` are not. llvm-mc
    /// relocates all of them, and a `call local@PLT` besides.
    fn defers_to_linker(&self, r: &crate::arch::SameSectionRef<'_>) -> bool {
        match r.binding {
            Binding::Local => false,
            Binding::Weak => true,
            Binding::Global => {
                !r.relaxable
                    || r.modifier.is_some()
                    || r.state.features & option::SHARED != 0
                        && r.visibility == crate::symbol::Visibility::Default
            }
        }
    }

    /// GNU as writes `call local` and `call local@PLT` as `PC32` against the
    /// label's section; llvm-mc keeps `PLT32`.
    fn section_relative_reloc(&self, reloc: u32) -> u32 {
        reloc::Abi::for_object_bits(self.bits).plt_as_pc32(reloc)
    }

    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        let abi = reloc::Abi::for_object_bits(self.bits);
        if pcrel {
            abi.pcrel(size)
        } else {
            abi.abs(size)
        }
    }

    fn reloc_for_symbol(&self, reloc: u32, name: &str) -> u32 {
        if name == "_GLOBAL_OFFSET_TABLE_" {
            reloc::Abi::for_object_bits(self.bits).got_base(reloc)
        } else {
            reloc
        }
    }

    fn modifier_reloc(&self, name: &str, size: u8, pcrel: bool) -> Option<u32> {
        let abi = reloc::Abi::for_object_bits(self.bits);
        match name {
            // `wrt ..sym` relocates against the symbol itself, with the plain
            // absolute or PC-relative type for the field.
            "sym" => {
                if pcrel {
                    abi.pcrel(size)
                } else {
                    abi.abs(size)
                }
            }
            // The TLS descriptor call is marked rather than filled in, so its
            // fixup is zero bytes wide; see `Abi::tlsdesc_call`.
            "tlscall" => (size == 0).then(|| abi.tlsdesc_call()),
            // `@SIZE` is the one modifier both ABIs spell the same way and
            // number differently, and the only one i386 shares with x86-64
            // outside the GOT and PLT.
            "size" => abi.size(size),
            // Every other i386 modifier names a 32-bit relocation.
            _ if abi == reloc::Abi::I386 => match name {
                "gotpc" => abi.gotpc(size),
                _ if size == 4 => reloc::Abi::i386_modifier(name),
                _ => None,
            },
            "plt" => (size == 4).then(|| abi.plt32()),
            "gotplt" | "pltoff" => reloc::Abi::large_model(name, size),
            // NASM spells the RIP-relative GOT load `wrt ..got`; `..gotpcrel`
            // is accepted too, as the GNU `@GOTPCREL` name.
            "gotpcrel" => abi.gotpcrel(size),
            "got" => abi.got(size, pcrel),
            "gotoff" => abi.gotoff(size),
            "gotpc" if size == 4 => abi.gotpc(size),
            _ => reloc::Abi::x86_64_tls_modifier(name, size),
        }
    }

    /// Mach-O's x86-64 modifiers are `@GOTPCREL` -- a load through the GOT in
    /// a RIP-relative operand, or in data the address of the GOT slot
    /// relative to the field -- and `@TLVP`, the address of a thread-local
    /// variable's descriptor, which llvm-mc takes in a RIP-relative operand
    /// and nowhere else. A branch cannot go through either.
    ///
    /// i386 has `@TLVP` alone, and takes it in an absolute operand instead,
    /// since the machine has no PC-relative addressing: `movl _v@TLVP, %eax`
    /// where the descriptor's address is known at link time, and
    /// `movl _v@TLVP-L0$pb(%eax), %ecx` where position-independent code has
    /// to reach it through a base register.
    fn modifier_class(
        &self,
        name: &str,
        kind: &crate::section::FixupKind,
    ) -> Option<crate::reloc::RelocClass> {
        use crate::reloc::RelocClass;
        match (name, kind.class) {
            (_, RelocClass::Branch) => None,
            ("gotpcrel", RelocClass::GotLoad) if self.bits == 64 => Some(RelocClass::GotLoad),
            ("gotpcrel", _) if self.bits == 64 => Some(RelocClass::Got),
            ("tlvp", _) if self.bits == 64 && kind.pcrel && kind.size == 4 => {
                Some(RelocClass::ThreadVariable)
            }
            ("tlvp", _) if self.bits == 32 && !kind.pcrel && kind.size == 4 => {
                Some(RelocClass::ThreadVariable)
            }
            _ => None,
        }
    }

    /// GNU as creates `_GLOBAL_OFFSET_TABLE_` for every modifier but `@PLT`,
    /// `@PLTOFF` and `@SIZE`, and marks the target of a TLS one thread-local.
    fn modifier_symbols(&self, name: &str) -> crate::arch::ModifierSymbols {
        let tls = matches!(
            name,
            "tlsgd"
                | "tlsldm"
                | "tlsld"
                | "gottpoff"
                | "tpoff"
                | "ntpoff"
                | "dtpoff"
                | "gotntpoff"
                | "indntpoff"
                | "tlsie"
                | "tlsdesc"
                | "tlscall"
        );
        let got = tls
            || matches!(name, "got" | "gotoff" | "gotpcrel" | "gotplt")
            || name == "gotpc" && reloc::Abi::for_object_bits(self.bits) == reloc::Abi::I386;
        crate::arch::ModifierSymbols {
            needs: got.then_some("_GLOBAL_OFFSET_TABLE_"),
            tls,
            // GOT entries belong to a symbol. Large-model GOTOFF64
            // relocations also keep local labels in GNU as.
            names_target: matches!(name, "got" | "gotpcrel") || name == "gotoff" && self.bits == 64,
        }
    }

    fn fixup_modifier_reloc(
        &self,
        name: &str,
        kind: &crate::section::FixupKind,
    ) -> crate::arch::FixupModifier {
        use crate::arch::FixupModifier;
        let abi = reloc::Abi::for_object_bits(self.bits);
        // Retain the encoder's instruction-specific GOT and TLS relocations.
        // On x86-64 the number also identifies the prefix to rewrite.
        if abi == reloc::Abi::I386 && name == "got" && kind.reloc == reloc::Abi::I386_GOT32X {
            return FixupModifier::Reloc(kind.reloc);
        }
        if abi == reloc::Abi::X86_64 && reloc::Abi::is_relaxable_x86_64(name, kind.reloc) {
            return FixupModifier::Reloc(kind.reloc);
        }
        // A size is unsigned, and no psABI has a sign-extending form of
        // `@SIZE`, so a 64-bit-mode displacement or a 64-bit operation's
        // immediate cannot carry one; GNU as refuses that pair. The same
        // field written with a 32-bit address size is zero-extended and takes
        // it: `movl x@SIZE(%eax), %ecx` assembles where `movl x@SIZE(%rax),
        // %ecx` does not.
        if name == "size" && abi.is_abs32_signed(kind.reloc) {
            return FixupModifier::Unknown;
        }
        match self.modifier_reloc(name, kind.size, kind.pcrel) {
            Some(r) => FixupModifier::Reloc(r),
            None => FixupModifier::Unknown,
        }
    }

    /// `@SIZE` is x86's size modifier, in both psABIs and both syntaxes.
    fn modifier_is_size(&self, name: &str) -> bool {
        name == "size"
    }

    /// `@PLT` is `L + A - P`, and in a static image the PLT entry `L` is the
    /// function itself; `@GOT` and `@GOTPCREL` need a GOT.
    fn flat_modifier(&self, name: &str) -> FlatModifier {
        if name == "plt" {
            FlatModifier::PcRelative
        } else {
            FlatModifier::LinkerOnly
        }
    }

    /// GNU as's conventions, as for every x86 encoding, except in a Mach-O
    /// object, which GNU as does not write at all. The object's class
    /// decides, not a `.code32` in a 64-bit file.
    ///
    /// Three constants move with the format. In a PE object GNU as numbers
    /// the return address column 32 rather than 16 on x86-64
    /// (`x86_dwarf2_return_column` under `OBJ_COFF` and `TE_PE`); llvm-mc,
    /// which writes the Mach-O objects, keeps the psABI's 16 and encodes an
    /// FDE's address as a pointer-sized distance (`DW_EH_PE_pcrel`) rather
    /// than the four-byte one GNU as writes.
    fn dwarf(&self, _state: &ArchState, format: crate::output::Format) -> DwarfTarget {
        let macho = format == crate::output::Format::MachO;
        let ra64 = if format.is_coff() { 32 } else { 16 };
        let cfi = match self.bits {
            64 => CfiTarget {
                data_align: -8,
                ra_column: ra64,
                initial: vec![cfi::Insn::DefCfa(7, 8), cfi::Insn::Offset(ra64, -8)],
                fde_encoding: if macho { 0x10 } else { 0x1b },
                // x32 uses 32-bit frame addresses and 64-bit stack slots.
                eh_frame_align: if self.x32 { 4 } else { 8 },
                cie_version: 1,
            },
            // The stack pointer is register 5 in Darwin's i386 numbering
            // and 4 in the psABI's; see `dwarf_register`.
            _ => CfiTarget {
                data_align: -4,
                ra_column: 8,
                initial: vec![
                    cfi::Insn::DefCfa(if macho { 5 } else { 4 }, 4),
                    cfi::Insn::Offset(8, -4),
                ],
                fde_encoding: if macho { 0x10 } else { 0x1b },
                eh_frame_align: 4,
                cie_version: 1,
            },
        };
        let flavor = if macho { Flavor::Llvm } else { Flavor::Gnu };
        DwarfTarget {
            cfi: Some(cfi),
            ..DwarfTarget::lines_only(flavor, 1)
        }
    }

    /// GNU as's `dw2_regnum` table, for the names it accepts in each class:
    /// the psABI numbering, which differs between the two word sizes.
    ///
    /// Darwin's i386 unwinding numbers two of them its own way, swapping
    /// `%esp` and `%ebp` (LLVM's `DWARFFlavour::X86_32_DarwinEH`), and
    /// numbers the rest as the psABI does.
    fn dwarf_register(
        &self,
        _state: &ArchState,
        format: crate::output::Format,
        name: &str,
    ) -> Option<u32> {
        let name = name.strip_prefix('%').unwrap_or(name);
        // `%st(0)` and `%st` are the same register.
        let name = match name.replace(' ', "").as_str() {
            "st" => "st0".to_string(),
            n if n.starts_with("st(") && n.ends_with(')') => format!("st{}", &n[3..n.len() - 1]),
            n => n.to_string(),
        };
        let name = name.as_str();
        // `ymm` and `zmm` registers unwind as the `xmm` register they extend.
        let vector = |max| {
            ["xmm", "ymm", "zmm"]
                .iter()
                .find_map(|p| numbered_register(name, p, max))
        };
        if self.bits == 64 {
            const GPR: [&str; 17] = [
                "rax", "rdx", "rcx", "rbx", "rsi", "rdi", "rbp", "rsp", "r8", "r9", "r10", "r11",
                "r12", "r13", "r14", "r15", "rip",
            ];
            const SEG: [&str; 6] = ["es", "cs", "ss", "ds", "fs", "gs"];
            if let Some(i) = GPR.iter().position(|r| *r == name) {
                return Some(i as u32);
            }
            if let Some(i) = SEG.iter().position(|r| *r == name) {
                return Some(50 + i as u32);
            }
            if let Some(v) = vector(31) {
                return Some(if v < 16 { 17 + v } else { 67 + v - 16 });
            }
            return match name {
                "rflags" | "eflags" => Some(49),
                "fs.base" => Some(58),
                "gs.base" => Some(59),
                "tr" => Some(62),
                "ldtr" => Some(63),
                "mxcsr" => Some(64),
                "fcw" => Some(65),
                "fsw" => Some(66),
                _ => numbered_register(name, "st", 7)
                    .map(|n| 33 + n)
                    .or_else(|| numbered_register(name, "mm", 7).map(|n| 41 + n))
                    .or_else(|| numbered_register(name, "k", 7).map(|n| 118 + n))
                    .or_else(|| numbered_register(name, "bnd", 3).map(|n| 126 + n)),
            };
        }
        const GPR: [&str; 10] = [
            "eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "eip", "eflags",
        ];
        const GPR_DARWIN: [&str; 10] = [
            "eax", "ecx", "edx", "ebx", "ebp", "esp", "esi", "edi", "eip", "eflags",
        ];
        let gpr = if format == crate::output::Format::MachO {
            &GPR_DARWIN
        } else {
            &GPR
        };
        const SEG: [&str; 6] = ["es", "cs", "ss", "ds", "fs", "gs"];
        if let Some(i) = gpr.iter().position(|r| *r == name) {
            return Some(i as u32);
        }
        if let Some(i) = SEG.iter().position(|r| *r == name) {
            return Some(40 + i as u32);
        }
        match name {
            "fcw" => Some(37),
            "fsw" => Some(38),
            "mxcsr" => Some(39),
            "tr" => Some(48),
            "ldtr" => Some(49),
            _ => numbered_register(name, "st", 7)
                .map(|n| 11 + n)
                .or_else(|| vector(7).map(|n| 21 + n))
                .or_else(|| numbered_register(name, "mm", 7).map(|n| 29 + n))
                .or_else(|| numbered_register(name, "k", 7).map(|n| 93 + n)),
        }
    }

    /// The compact unwind word `__LD,__compact_unwind` holds for a frame,
    /// which on x86 describes a frame pointer prologue, a frameless function
    /// whose stack adjustment the word itself holds, or a frameless one whose
    /// adjustment the word only points the linker at.
    ///
    /// `DarwinX86AsmBackend::generateCompactUnwindEncoding` reads the
    /// directives a compiler writes and gives up on anything else:
    /// `.cfi_def_cfa_register` has to name the frame pointer, each
    /// `.cfi_offset` has to name one of the six callee-saved registers the
    /// word can hold, and behind a frame pointer the lowest of them has to
    /// sit directly below the saved frame pointer. Giving up means
    /// `UNWIND_X86_MODE_DWARF`, which asks the linker for the frame table
    /// instead. Where arm64 gives each pair of saved registers a bit of its
    /// own, x86 writes the registers themselves -- in the order they were
    /// saved, three bits each, behind a frame pointer, and as the number of
    /// the permutation they form where there is none, which is what makes
    /// six of them fit in ten bits.
    ///
    /// A frame with no directives at all gets a word of zero, which is no
    /// entry in the table rather than an entry describing nothing.
    fn macho_compact_unwind(&self, insns: &[cfi::Insn], canonical: bool) -> Option<u32> {
        use cfi::Insn;

        const MODE_BP_FRAME: u32 = 0x0100_0000;
        const MODE_STACK_IMMD: u32 = 0x0200_0000;
        const MODE_STACK_IND: u32 = 0x0300_0000;
        const MODE_DWARF: u32 = 0x0400_0000;
        // Five of the six registers is all a frame pointer's word has room
        // for; llvm-mc drops the sixth rather than give up.
        const BP_FRAME_REGISTERS: u32 = 0x0000_7fff;

        let wide = self.bits == 64;
        // The six registers the word can name, numbered 1 to 6 in this
        // order, as `.cfi_offset` names them: the callee-saved ones of each
        // ABI, and the frame pointer last. A 32-bit number is Darwin's,
        // which is the only numbering a compact unwind table is read in; see
        // [`X86::dwarf_register`].
        let order: [u32; 6] = if wide {
            [3, 12, 13, 14, 15, 6]
        } else {
            [3, 1, 2, 7, 6, 4]
        };
        let frame_pointer = if wide { 6 } else { 4 };
        // The stack slot a saved register takes, which is also the unit the
        // word counts a stack adjustment in.
        let slot = if wide { 8i64 } else { 4 };

        // `.cfi_signal_frame` is not an instruction, only a note on the
        // frame, and llvm-mc's list of instructions never holds one.
        let insns: Vec<&Insn> = insns.iter().filter(|i| **i != Insn::Mark).collect();
        if insns.is_empty() {
            return Some(0);
        }
        if !canonical {
            return Some(MODE_DWARF);
        }

        let mut saved: Vec<u32> = Vec::new();
        let mut has_fp = false;
        let mut stack = 0i64;
        let mut lowest = i64::MAX;
        // The bytes of the pushes that saved the registers, which the
        // indirect form counts to find the stack adjustment's own
        // instruction.
        let mut pushes = 0u32;
        for insn in insns {
            match *insn {
                Insn::DefCfaRegister(reg) => {
                    if reg != frame_pointer {
                        return Some(MODE_DWARF);
                    }
                    // What came before set the frame pointer up, and the
                    // mode says so by itself.
                    saved.clear();
                    lowest = i64::MAX;
                    has_fp = true;
                }
                // The last adjustment is the frame's size; the ones before
                // it described the prologue on its way there.
                Insn::DefCfaOffset(by) => stack = by,
                Insn::Offset(reg, at) => {
                    if saved.len() == order.len() {
                        return Some(MODE_DWARF);
                    }
                    saved.push(reg);
                    lowest = lowest.min(at.abs());
                    pushes += if wide && (12..=15).contains(&reg) {
                        2
                    } else {
                        1
                    };
                }
                _ => return Some(MODE_DWARF),
            }
        }
        let Some(numbers) = saved
            .iter()
            .map(|r| order.iter().position(|o| o == r).map(|i| i as u32 + 1))
            .collect::<Option<Vec<u32>>>()
        else {
            return Some(MODE_DWARF);
        };
        let count = numbers.len() as u32;

        if has_fp {
            // A register saved anywhere but in the run directly below the
            // saved frame pointer, which is itself below the return address,
            // is one the word cannot place.
            if count != 0 && lowest != 3 * slot {
                return Some(MODE_DWARF);
            }
            let regs = numbers
                .iter()
                .enumerate()
                .fold(0, |w, (i, n)| w | (n << (3 * i)));
            return Some(MODE_BP_FRAME | (count << 16) | (regs & BP_FRAME_REGISTERS));
        }

        let size = stack / slot;
        let registers = (count << 10) | compact_unwind_permutation(&numbers);
        Some(match u8::try_from(size) {
            // The adjustment fits in the eight bits the word has for it.
            Ok(size) => MODE_STACK_IMMD | (u32::from(size) << 16) | registers,
            // It does not, so the linker reads it out of the `sub` that made
            // the frame. The word carries the offset of that instruction's
            // immediate, past the pushes that saved the registers and past
            // the two or three bytes of opcode before it, and how many slots
            // those pushes took, which the `sub` does not account for.
            Err(_) => {
                let at = if wide { 3 } else { 2 } + pushes;
                MODE_STACK_IND | (at << 16) | ((count + 1) << 13) | registers
            }
        })
    }

    /// The same swap of `%esp` and `%ebp` as [`X86::dwarf_register`], which
    /// takes a Darwin i386 register back to the number the psABI gives it.
    fn dwarf_debug_register(&self, format: crate::output::Format, reg: u32) -> u32 {
        if self.bits != 32 || format != crate::output::Format::MachO {
            return reg;
        }
        match reg {
            4 => 5,
            5 => 4,
            _ => reg,
        }
    }

    fn is_mnemonic(&self, name: &str) -> bool {
        insn::is_mnemonic(name) || prefix_kind(name).is_some()
    }

    fn nop_fill(&self, state: &ArchState, len: u64) -> Vec<u8> {
        if state.cpu_features[1] == classic::NOP_OFF
            || state.cpu_features[1] != classic::NOP_ON
                && ((classic::I8086..classic::I686).contains(&state.cpu_features[0])
                    || state.cpu_features[0] == classic::GENERIC32)
        {
            return vec![0x90; len as usize];
        }
        encode::nop_bytes(state.bits, len as usize)
    }

    fn assemble(&self, cx: &mut AsmCtx<'_>, req: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        let cache = match cx.state.syntax {
            Syntax::Att => &self.att,
            Syntax::Intel => &self.intel,
        };
        let abi = reloc::Abi::for_object_bits(self.bits);
        // Reuse the two temporary vectors across instructions. An invalid
        // line can have arbitrarily many operands, so only keep small buffers.
        let mut buffers = self.buffers.take();
        let result = assemble_inner(cx, req, cache, Prefixes::default(), abi, 0, &mut buffers);
        if buffers.ops.capacity() <= 16 {
            buffers.ops.clear();
            buffers.matches.clear();
            self.buffers.set(buffers);
        }
        result
    }

    fn directive(&self, cx: &mut AsmCtx<'_>, name: &str, cur: &mut Cursor<'_>) -> bool {
        match name {
            ".nops" => {
                nops::directive(cx, cur, self.bits);
                true
            }
            ".code16" | ".code32" | ".code64" => {
                let bits: u8 = name[5..].parse().expect("literal is numeric");
                if bits == 64 && cx.format == crate::output::Format::Omf {
                    cx.error(cur.peek().span, "OMF does not support 64-bit code");
                    return true;
                }
                if bits == 64 && cx.state.cpu_features[0] == classic::GENERIC32 {
                    cx.error(cur.peek().span, "generic32 does not support 64-bit code");
                    return true;
                }
                cx.state.bits = bits;
                cx.state.features &= !CODE16GCC;
                true
            }
            ".code16gcc" => {
                cx.state.bits = 16;
                cx.state.features |= CODE16GCC;
                true
            }
            ".allow_index_reg" | ".disallow_index_reg" => {
                if name == ".allow_index_reg" {
                    cx.state.features |= ALLOW_INDEX_REG;
                } else {
                    cx.state.features &= !ALLOW_INDEX_REG;
                }
                true
            }
            ".intel_syntax" | ".att_syntax" => {
                let intel = name == ".intel_syntax";
                let prefix = if cur.at_end() {
                    // GAS permits bare Intel registers by default on
                    // targets with a leading underscore on C symbols.
                    !(intel
                        && (cx.format == crate::output::Format::MachO
                            || cx.format.is_coff() && self.bits == 32))
                } else {
                    let tok = cur.advance();
                    match tok.ident().map(|n| cx.name(n)) {
                        Some(s) if s.eq_ignore_ascii_case("prefix") => true,
                        Some(s) if s.eq_ignore_ascii_case("noprefix") => false,
                        _ => {
                            cx.error(tok.span, "expected `prefix` or `noprefix`");
                            return true;
                        }
                    }
                };
                cx.state.syntax = if intel { Syntax::Intel } else { Syntax::Att };
                cx.state.intel_register_prefix = intel && prefix;
                if !intel && !prefix {
                    cx.state.features |= ATT_NOPREFIX;
                } else {
                    cx.state.features &= !ATT_NOPREFIX;
                }
                true
            }
            _ => false,
        }
    }
}

/// The ten bits a frameless compact unwind word gives the registers it
/// saved, which hold their order rather than the registers themselves.
///
/// There are six registers the word can name and at most six saved, so there
/// are 1,956 possibilities and ten bits is enough for a number of one of
/// them. `encodeCompactUnwindRegistersWithoutFrame` arrives at that number
/// by renumbering each register by how many of the ones saved before it are
/// lower -- which leaves one fewer choice at each step -- and reading the
/// result as a number whose digits run in a radix of their own.
fn compact_unwind_permutation(numbers: &[u32]) -> u32 {
    // The registers sit at the end of six slots, so that the digits of a
    // shorter list are the last digits of a longer one's.
    let mut slots = [0u32; 6];
    let first = slots.len() - numbers.len();
    slots[first..].copy_from_slice(numbers);
    let mut digit = [0u32; 6];
    for i in first..slots.len() {
        let lower = (first..i).filter(|&j| slots[j] < slots[i]).count() as u32;
        digit[i] = slots[i] - lower - 1;
    }
    let d = digit;
    match numbers.len() {
        6 => 120 * d[0] + 24 * d[1] + 6 * d[2] + 2 * d[3] + d[4],
        5 => 120 * d[1] + 24 * d[2] + 6 * d[3] + 2 * d[4] + d[5],
        4 => 60 * d[2] + 12 * d[3] + 3 * d[4] + d[5],
        3 => 20 * d[3] + 4 * d[4] + d[5],
        2 => 5 * d[4] + d[5],
        1 => d[5],
        _ => 0,
    }
}

/// Set in `ArchState::features` by `.code16gcc`: 16-bit code in which the
/// stack instructions and calls default to 32 bits, as GCC's 32-bit output
/// assumes when it is assembled to run in real mode.
pub const CODE16GCC: u64 = 1 << 0;
/// GAS pseudo-registers EIZ and RIZ explicitly request the no-index SIB code.
const ALLOW_INDEX_REG: u64 = 1 << 1;
const NO_RELAX_RELOCATIONS: u64 = 1 << 2;
const X32: u64 = 1 << 3;
const HLE: u64 = 1 << 4;
const ATT_NOPREFIX: u64 = 1 << 5;

/// In either GNU syntax, `noprefix` makes the percent sign optional.
pub(crate) fn requires_register_prefix(state: &ArchState) -> bool {
    match state.syntax {
        Syntax::Intel => state.intel_register_prefix,
        Syntax::Att => state.features & ATT_NOPREFIX == 0,
    }
}

/// A prefix mnemonic, which attaches to the instruction written after it.
enum PrefixKind {
    Lock,
    Rep(u8),
    Hle(u8),
    Bnd,
    Notrack,
    Segment(u8),
    /// A literal REX byte, unlike the optional `{rex}` preference.
    Rex(u8),
    /// `data16`/`data32`: the operand size override, with its size.
    Data(u8),
    /// `addr16`/`addr32`: the address size override, with its size.
    Addr(u8),
    /// `{vex}`, `{vex3}`, `{evex}`, `{rex}`, `{rex2}`: which encoding to
    /// choose. Emits nothing of its own.
    Encoding(encode::EncodingPrefix),
    Displacement(u8),
    Direction(Direction),
    NoImm8s,
    NoOptimize,
    /// `{nf}`: APX's no-flags form of the instruction.
    NoFlags,
}

fn prefix_kind(mnemonic: &str) -> Option<PrefixKind> {
    use encode::EncodingPrefix as E;
    Some(match mnemonic {
        "{vex}" | "{vex2}" => PrefixKind::Encoding(E::Vex),
        "{vex3}" => PrefixKind::Encoding(E::Vex3),
        "{evex}" => PrefixKind::Encoding(E::Evex),
        "{rex}" => PrefixKind::Encoding(E::Rex),
        "{rex2}" => PrefixKind::Encoding(E::Rex2),
        "{nf}" => PrefixKind::NoFlags,
        "{disp8}" => PrefixKind::Displacement(1),
        "{disp16}" => PrefixKind::Displacement(2),
        "{disp32}" => PrefixKind::Displacement(4),
        "{load}" => PrefixKind::Direction(Direction::Load),
        "{store}" => PrefixKind::Direction(Direction::Store),
        "{noimm8s}" => PrefixKind::NoImm8s,
        "{nooptimize}" => PrefixKind::NoOptimize,
        "lock" => PrefixKind::Lock,
        "xacquire" => PrefixKind::Hle(0xf2),
        "xrelease" => PrefixKind::Hle(0xf3),
        "bnd" => PrefixKind::Bnd,
        "notrack" => PrefixKind::Notrack,
        "rep" | "repe" | "repz" => PrefixKind::Rep(0xf3),
        "repne" | "repnz" => PrefixKind::Rep(0xf2),
        "es" | "cs" | "ss" | "ds" | "fs" | "gs" => {
            let r = reg::lookup(mnemonic).expect("segment names are in the register table");
            PrefixKind::Segment(encode::segment_prefix(r).expect("segment has a prefix byte"))
        }
        // Taken and not-taken branch hints share segment override bytes.
        "ht" => PrefixKind::Segment(0x3e),
        "hnt" => PrefixKind::Segment(0x2e),
        "data16" | "word" => PrefixKind::Data(16),
        "data32" | "dword" => PrefixKind::Data(32),
        "addr16" | "aword" => PrefixKind::Addr(16),
        "addr32" | "adword" => PrefixKind::Addr(32),
        // GNU as spells W/R/X/B as 64/x/y/z in its original syntax.
        "rex" => PrefixKind::Rex(0x40),
        "rexz" | "rex.b" => PrefixKind::Rex(0x41),
        "rexy" | "rex.x" => PrefixKind::Rex(0x42),
        "rexyz" | "rex.xb" => PrefixKind::Rex(0x43),
        "rexx" | "rex.r" => PrefixKind::Rex(0x44),
        "rexxz" | "rex.rb" => PrefixKind::Rex(0x45),
        "rexxy" | "rex.rx" => PrefixKind::Rex(0x46),
        "rexxyz" | "rex.rxb" => PrefixKind::Rex(0x47),
        "rex64" | "rex.w" => PrefixKind::Rex(0x48),
        "rex64z" | "rex.wb" => PrefixKind::Rex(0x49),
        "rex64y" | "rex.wx" => PrefixKind::Rex(0x4a),
        "rex64yz" | "rex.wxb" => PrefixKind::Rex(0x4b),
        "rex64x" | "rex.wr" => PrefixKind::Rex(0x4c),
        "rex64xz" | "rex.wrb" => PrefixKind::Rex(0x4d),
        "rex64xy" | "rex.wrx" => PrefixKind::Rex(0x4e),
        "rex64xyz" | "rex.wrxb" => PrefixKind::Rex(0x4f),
        _ => return None,
    })
}

/// NASM places FAR on either side of the offset size. A far memory
/// reference uses the same FF /3 or /5 rows as AT&T lcall or ljmp.
fn nasm_far_width(cx: &AsmCtx<'_>, cur: &mut Cursor<'_>) -> Option<u8> {
    let word = |i| cur.nth(i).ident().map(|n| cx.name(n)).unwrap_or("");
    let far_first = word(0).eq_ignore_ascii_case("far");
    if !far_first && !word(1).eq_ignore_ascii_case("far") {
        return None;
    }
    let size = operand::size_keyword(&word(usize::from(far_first)).to_ascii_lowercase());
    if !far_first && size.is_none() {
        return None;
    }
    cur.advance();
    if let Some(w) = size {
        cur.advance();
        Some(w.saturating_mul(8))
    } else {
        Some(cx.state.bits)
    }
}

fn assemble_inner(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    cache: &super::Mnemonics<Option<Dispatch>>,
    mut prefixes: Prefixes,
    abi: reloc::Abi,
    depth: u32,
    buffers: &mut Buffers,
) -> Option<Vec<Variant>> {
    let entry = cache.get(req.mnemonic, cx.name(req.mnemonic), |s| {
        Dispatch::new(s, cx.state.syntax)
    });
    let mnemonic = entry.text.as_str();
    if depth > 12 {
        cx.error(req.span, "too many instruction prefixes");
        return None;
    }
    // GNU as treats WAIT as a CPU instruction and its synonym FWAIT as
    // an x87 instruction. They share one encoding.
    if cx.state.cpu_features[0] == classic::GENERIC32 && mnemonic == "fwait" {
        cx.error(req.mnemonic_span, "`fwait` requires an x87 coprocessor");
        return None;
    }

    // `lock`, `rep`, `fs` and friends prefix the instruction that follows.
    if let Some(kind) = prefix_kind(mnemonic) {
        let bits = cx.state.bits;
        let mut cur = req.cursor();
        let repeated = match kind {
            PrefixKind::Lock => prefixes.lock || prefixes.rep.is_some() && !prefixes.hle,
            PrefixKind::Hle(_) => prefixes.rep.is_some(),
            PrefixKind::Rep(_) | PrefixKind::Bnd => prefixes.lock || prefixes.rep.is_some(),
            PrefixKind::Segment(_) | PrefixKind::Notrack => prefixes.seg.is_some(),
            PrefixKind::Rex(byte) => !cur.at_end() && prefixes.rex & byte & 0xf != 0,
            PrefixKind::Data(_) => prefixes.data,
            PrefixKind::Addr(_) => prefixes.addr,
            _ if req.cursor().at_end() => {
                cx.error(
                    req.mnemonic_span,
                    format!("`{mnemonic}` needs an instruction after it"),
                );
                return None;
            }
            _ => false,
        };
        if repeated {
            cx.error(req.mnemonic_span, "same type of prefix used twice");
            return None;
        }
        match kind {
            PrefixKind::Lock => prefixes.lock = true,
            PrefixKind::Rep(r) => prefixes.rep = Some(r),
            PrefixKind::Hle(byte) => {
                if cx.state.features & HLE == 0 {
                    cx.error(req.mnemonic_span, format!("`{mnemonic}` requires HLE"));
                    return None;
                }
                prefixes.rep = Some(byte);
                prefixes.hle = true;
            }
            PrefixKind::Bnd => {
                if cx.state.cpu_features[0] != 0 {
                    cx.error(req.mnemonic_span, "`bnd` requires MPX");
                    return None;
                }
                prefixes.rep = Some(0xf2);
                prefixes.bnd = true;
            }
            PrefixKind::Notrack => {
                if cx.state.cpu_features[0] != 0 {
                    cx.error(
                        req.mnemonic_span,
                        "`notrack` requires CET indirect branch tracking",
                    );
                    return None;
                }
                prefixes.seg = Some(0x3e);
                prefixes.notrack = true;
            }
            PrefixKind::Segment(s) => prefixes.seg = Some(s),
            PrefixKind::Rex(byte) => {
                if bits != 64 {
                    cx.error(req.mnemonic_span, "REX prefixes require 64-bit mode");
                    return None;
                }
                if !cur.at_end() {
                    prefixes.rex |= byte;
                }
            }
            PrefixKind::Encoding(e) => {
                if e == encode::EncodingPrefix::Rex2 && cx.state.cpu_features[0] != 0 {
                    cx.error(req.mnemonic_span, "`{rex2}` requires APX");
                    return None;
                }
                // `{rex2}` wins over `{rex}` whichever order the two were
                // written in, as GNU as resolves the pair.
                if prefixes.encoding != Some(encode::EncodingPrefix::Rex2)
                    || e != encode::EncodingPrefix::Rex
                {
                    prefixes.encoding = Some(e);
                }
            }
            PrefixKind::NoFlags => prefixes.nf = true,
            PrefixKind::NoImm8s => prefixes.no_imm8s = true,
            PrefixKind::NoOptimize => prefixes.no_optimize = true,
            PrefixKind::Direction(d) => prefixes.direction = Some(d),
            PrefixKind::Displacement(2) if bits == 64 => {
                cx.error(
                    req.mnemonic_span,
                    "`{disp16}` is not available in 64-bit mode",
                );
                return None;
            }
            PrefixKind::Displacement(w) => prefixes.displacement = Some(w),
            // A size prefix names the size it switches to, so the mode's own
            // size is refused as redundant, and long mode has no 32-bit
            // operand or 16-bit address prefix to write.
            PrefixKind::Data(size) | PrefixKind::Addr(size) => {
                let data = matches!(kind, PrefixKind::Data(_));
                let (native, missing) = if data { (32, 32) } else { (64, 16) };
                let native = if bits == 64 { native } else { bits };
                if bits == 64 && size == missing {
                    cx.error(
                        req.mnemonic_span,
                        format!("`{mnemonic}` is not available in 64-bit mode"),
                    );
                    return None;
                }
                if size == native {
                    cx.error(
                        req.mnemonic_span,
                        format!("`{mnemonic}` is redundant in {bits}-bit mode"),
                    );
                    return None;
                }
                if data {
                    prefixes.data = true;
                } else {
                    prefixes.addr = true;
                }
            }
        }
        if cur.at_end() {
            // A bare prefix on its own line emits just the prefix byte.
            if prefixes.hle && (prefixes.lock || !matches!(kind, PrefixKind::Hle(_))) {
                cx.error(req.span, "expected an instruction after the HLE prefix");
                return None;
            }
            let mut bytes = Vec::new();
            if let Some(s) = prefixes.seg {
                bytes.push(s);
            }
            if classic::pre_386(cx.state)
                && (prefixes.addr || prefixes.data || matches!(prefixes.seg, Some(0x64 | 0x65)))
            {
                cx.error(req.span, "this prefix requires an 80386 or later");
                return None;
            }
            if prefixes.addr {
                bytes.push(0x67);
            }
            if prefixes.data {
                bytes.push(0x66);
            }
            if let Some(r) = prefixes.rep {
                bytes.push(r);
            }
            if prefixes.lock && cx.state.features & option::OMIT_LOCK == 0 {
                bytes.push(0xf0);
            }
            if prefixes.rex != 0 {
                bytes.push(prefixes.rex);
            }
            // A final REX mnemonic is a byte in its own right. In the
            // AMD64 psABI Table 10.1 TLS sequence this is a lone `rex64`.
            if let PrefixKind::Rex(byte) = kind {
                bytes.push(byte);
            }
            return Some(vec![Variant::new(bytes)]);
        }
        // GNU as on Linux also accepts the older `rex64/fxsave` spelling.
        cur.eat_punct(Punct::Slash);
        let tok = cur.advance();
        // The parser reads a `{...}` pseudo-prefix as a mnemonic only where a
        // statement begins, so a second one -- `{evex} {nf} add` -- still has
        // its braces here and is put back together the same way.
        let braced = tok.is_punct(Punct::LBrace)
            && matches!(cur.peek().kind, TokKind::Ident(_))
            && cur.nth(1).is_punct(Punct::RBrace);
        let (next, next_span) = if braced {
            let TokKind::Ident(word) = cur.advance().kind else {
                unreachable!("the token was checked to be an identifier")
            };
            let close = cur.advance();
            let text = format!("{{{}}}", cx.name(word).to_ascii_lowercase());
            (cx.interner.intern(&text), tok.span.to(close.span))
        } else if let Some(n) = tok.ident() {
            (n, tok.span)
        } else {
            cx.error(tok.span, "expected an instruction after a prefix");
            return None;
        };
        let sub = InsnRequest {
            mnemonic: next,
            mnemonic_span: next_span,
            operands: cur.rest(),
            span: req.span,
        };
        return assemble_inner(cx, &sub, cache, prefixes, abi, depth + 1, buffers);
    }

    let syntax = cx.state.syntax;
    let bits = cx.state.bits;

    let mut cur = req.cursor();
    // VIA spells these mnemonics both with and without a hyphen.
    // Keep ordinary subtraction in the operand list intact.
    let joined;
    let mnemonic = if matches!(mnemonic, "xcrypt" | "xstore")
        && cur.check_punct(Punct::Minus)
        && let Some(suffix) = cur.nth(1).ident()
        && cur.peek().span.lo == req.mnemonic_span.hi
        && cur.nth(1).span.lo == cur.peek().span.hi
    {
        joined = format!("{mnemonic}{}", cx.name(suffix).to_ascii_lowercase());
        cur.advance();
        cur.advance();
        joined.as_str()
    } else {
        mnemonic
    };
    let mut far_width = None;
    let lookup = if cx.dialect == crate::lexer::Dialect::Nasm
        && matches!(mnemonic, "call" | "jmp")
        && let Some(w) = nasm_far_width(cx, &mut cur)
    {
        far_width = Some(w);
        if mnemonic == "call" { "lcall" } else { "ljmp" }
    } else {
        mnemonic
    };
    // Changing the mnemonic before row selection preserves all ordinary
    // register, memory and EVEX decorator checks on the unaligned form.
    let lookup = if cx.state.features & option::UNALIGNED_MOVES != 0 {
        match lookup {
            "movaps" => "movups",
            "movapd" => "movupd",
            "movdqa" => "movdqu",
            "vmovaps" => "vmovups",
            "vmovapd" => "vmovupd",
            "vmovdqa" => "vmovdqu",
            "vmovdqa32" => "vmovdqu32",
            "vmovdqa64" => "vmovdqu64",
            _ => lookup,
        }
    } else {
        lookup
    };
    // Hyphenated aliases, NASM far branches and unaligned moves can
    // change the lookup spelling after the first token.
    let alternate;
    let dispatch = if lookup == entry.text {
        entry.info.as_ref()
    } else {
        alternate = Dispatch::new(lookup, syntax);
        alternate.as_ref()
    };
    let gnu_intel = syntax == Syntax::Intel && cx.dialect == crate::lexer::Dialect::Gas;
    let mut intel_suffix = gnu_intel && dispatch.is_none();
    let suffix = if intel_suffix {
        intel_suffix_form(lookup).map(|resolved| Dispatch::for_rows(lookup, resolved))
    } else {
        None
    };
    let Some(dispatch) = dispatch.or(suffix.as_ref()) else {
        cx.error(
            req.mnemonic_span,
            format!("unknown instruction `{mnemonic}`"),
        );
        return None;
    };
    let Dispatch {
        mut resolved,
        relative,
        preserve_base,
        ..
    } = *dispatch;
    // A `q` suffix names a size only long mode has. (`movq` in 32-bit code
    // is still the MMX and SSE move.)
    if bits != 64 && resolved.opsize == Some(64) && resolved.fallback.is_empty() {
        cx.error(
            req.mnemonic_span,
            format!("`{mnemonic}` is only available in 64-bit mode"),
        );
        return None;
    }

    // For a bare address no register fixes its width. An explicit address
    // prefix changes the displacement width, including on a moffs form.
    let addr_size = prefixes.address_size(bits);

    // Parse the operand list. `short` and `near` are only read as the width
    // of a displacement, so they are offered to the parser for an instruction
    // that has a relative form and are an unknown name anywhere else, as they
    // are to NASM.
    // `{dfv=...}` qualifies the instruction rather than an operand, and GNU as
    // writes it between the mnemonic and the first operand with no comma, so
    // it is read here instead of being parsed as one.
    if cur.check_punct(Punct::LBrace) {
        let mut p = OperandParser {
            cx,
            syntax,
            addr_size,
            relative: false,
            preserve_base: false,
        };
        if let Some(found) = p.dfv_suffix(&mut cur) {
            prefixes.dfv = Some(found?);
        }
    }
    let Buffers { ops, matches } = buffers;
    for piece in cur.comma_slices() {
        if piece.is_empty() {
            cx.error(req.span, "empty operand");
            return None;
        }
        let mut pc = Cursor::new(piece);
        let mut p = OperandParser {
            cx,
            syntax,
            addr_size,
            relative,
            preserve_base,
        };
        let o = p.parse(&mut pc)?;
        if !pc.at_end() && !pc.is_empty() {
            cx.error(pc.peek().span, "unexpected token after operand");
            return None;
        }
        ops.push(o);
    }
    if let Some(width) = far_width {
        if cx.format == crate::output::Format::Omf
            && let [o] = ops.as_mut_slice()
            && let OperandKind::Imm(off) | OperandKind::Rel(off) = o.kind
            && o.size_hint.is_none()
        {
            // The segment half uses the same preferred frame as SEG label.
            let op = cx.interner.intern("\0seg");
            let seg = cx
                .exprs
                .alloc(crate::expr::ExprKind::Modifier(op, off), o.span);
            o.kind = OperandKind::FarPtr { seg, off };
        } else if !matches!(ops.as_slice(), [o] if o.is_mem() && o.size_hint.is_none()) {
            cx.error(
                req.span,
                "`far` needs a memory pointer, use `segment:offset` for a direct branch",
            );
            return None;
        }
        resolved.opsize = Some(width);
    }
    for o in ops.iter_mut() {
        fold_operand(cx, o);
    }
    // MPX has no 16-bit effective address. For a displacement-only
    // address in .code16 GNU as supplies an address-size override.
    if bits == 16 && mnemonic.starts_with("bnd") {
        for operand in ops.iter_mut() {
            if let OperandKind::Mem(m) = &mut operand.kind
                && m.base.is_none()
                && m.index.is_none()
            {
                m.addr_size = 4;
                prefixes.addr = true;
            }
        }
    }

    // The table is written in Intel order, so AT&T operands are reversed —
    // except for `enter` and `bound`, whose AT&T operands GNU as has always
    // taken in Intel order, and llvm-mc with it, and for the instructions
    // that only name their implicit registers, which GNU as lists in the same
    // order in both syntaxes.
    let named = |name: &str| {
        mnemonic
            .strip_prefix(name)
            .is_some_and(|s| matches!(s, "" | "b" | "w" | "l" | "q"))
    };
    let implicit = matches!(
        mnemonic,
        "monitor"
            | "monitorx"
            | "mwait"
            | "mwaitx"
            | "tpause"
            | "umwait"
            | "invlpga"
            | "invlpgb"
            | "pvalidate"
            | "rmpadjust"
            | "rmpquery"
    ) || mnemonic == "rmpupdate" && !ops.iter().any(Operand::is_mem);
    if syntax == Syntax::Att && !named("enter") && !named("bound") && !implicit {
        ops.reverse();
    }
    // Writemasks belong to the destination, including a memory store.
    // Check before merging the operands' decorators into the EVEX prefix.
    if let Some(o) = ops
        .iter()
        .skip(1)
        .find(|o| o.decor.mask.is_some() || o.decor.zeroing)
    {
        cx.error(
            o.decor.span,
            "a writemask or `{z}` belongs on the destination",
        );
        return None;
    }
    // The RMP memory spelling only supplies a segment and address size.
    // Warn about components the processor cannot use instead of silently
    // discarding the source address.
    if matches!(mnemonic, "rmpread" | "rmpupdate") {
        for op in ops.iter() {
            if let OperandKind::Mem(m) = &op.kind {
                let expected = if m.addr_size == 4 { "ecx" } else { "rcx" };
                if m.base != reg::lookup(expected) || m.index.is_some() || m.disp.is_some() {
                    cx.diags.warning(
                        m.span,
                        format!("`{mnemonic}` implicitly uses the address in `{expected}`"),
                    );
                }
            }
        }
    }
    // `imul $imm, %reg` multiplies the register in place: it is the
    // three-operand form with the register as both source and destination.
    // APX's `imulzu` has the same shape, and `clr` names the one register its
    // encoding holds twice.
    if (named("imul") || named("imulzu"))
        && ops.len() == 2
        && ops[0].reg().is_some()
        && matches!(ops[1].kind, OperandKind::Imm(_))
    {
        ops.insert(1, ops[0].clone());
    }
    if named("clr") || gnu_intel && mnemonic == "clrd" {
        if ops.len() != 1 || ops[0].reg().is_none() {
            cx.error(req.span, "`clr` requires a single general register");
            return None;
        }
        ops.push(ops[0].clone());
    }
    // AT&T MOVSB/W/L with a register destination means sign extension,
    // while a pair of memory operands still names a string operation.
    if syntax == Syntax::Att
        && matches!(mnemonic, "movsb" | "movsw" | "movsl")
        && ops.len() == 2
        && ops[0].reg().is_some()
    {
        resolved = resolve_size_suffix("movsx", suffix_width(mnemonic.as_bytes()[4])?)?;
    }
    // AT&T writes a direct far pointer as two immediates, segment first.
    if syntax == Syntax::Att
        && ops.len() == 2
        && dispatch.far
        && let (OperandKind::Imm(off), OperandKind::Imm(seg)) = (&ops[0].kind, &ops[1].kind)
    {
        let span = ops[1].span.to(ops[0].span);
        let pointer = Operand {
            kind: OperandKind::FarPtr {
                seg: *seg,
                off: *off,
            },
            size_hint: None,
            decor: Default::default(),
            span,
        };
        ops.clear();
        ops.push(pointer);
    }

    // GAS reads a constant as a signed word before .code16gcc widens
    // an unsuffixed push or far call. A specified long form reads it as
    // a dword from the start.
    if cx.state.features & CODE16GCC != 0
        && matches!(mnemonic, "push" | "lcall")
        && let [operand] = ops.as_mut_slice()
        && let OperandKind::Imm(expr) | OperandKind::FarPtr { off: expr, .. } = &mut operand.kind
        && let Some(value @ 0x8000..=0xffff) = cx.constant(*expr)
        && cx.find_modifier_for(*expr).is_none()
    {
        *expr = cx.exprs.int(value as i16 as u64, cx.exprs.span(*expr));
    }

    // A size keyword on one operand fixes the operation width: `mov [eax],
    // byte 1` is a byte store, though the memory operand itself is unsized.
    // NASM lets the keyword ride on whichever operand it likes, so the hint
    // is carried to an unsized memory operand from a sized sibling.
    if syntax == Syntax::Intel
        && let Some(hint) = immediate_size_hint(ops)
    {
        for o in ops.iter_mut() {
            if o.is_mem() && o.size_hint.is_none() {
                o.size_hint = Some(hint);
            }
        }
    }

    // `{rn-sae}` occupies an operand slot in the source but encodes as bits in
    // the EVEX prefix, so it is lifted out before the operands are matched.
    let mut controls = ops
        .iter()
        .enumerate()
        .filter_map(|(pos, o)| o.rounding().map(|ctl| (pos, ctl, o.span)));
    let rounding = if let Some((pos, ctl, span)) = controls.next() {
        if let Some((_, _, duplicate)) = controls.next() {
            cx.error(duplicate, "only one rounding-control decorator is allowed");
            return None;
        }
        if cx.dialect != crate::lexer::Dialect::Nasm && !rounding_in_place(ops, pos, syntax) {
            cx.error(span, "the rounding-control operand is misplaced");
            return None;
        }
        ops.remove(pos);
        Some((ctl, span))
    } else {
        None
    };

    // A 32-bit register write clears the high half in long mode. NASM
    // uses B8+rd imm32 for unsigned constants and REX.W C7 /0 imm32
    // for negative signed ones. An address still needs a full imm64.
    let mut deferred_mov = false;
    let mut mov_width = None;
    if cx.dialect == crate::lexer::Dialect::Nasm
        && bits == 64
        && matches!(mnemonic, "mov" | "movq")
        && let [dst, src] = ops.as_mut_slice()
        && let (OperandKind::Reg(r), OperandKind::Imm(e)) = (&mut dst.kind, &src.kind)
        && r.is_gpr()
        && r.size == 8
    {
        match src.size_hint {
            Some(4) => mov_width = Some(4),
            Some(8) | None if src.decor.strict => mov_width = Some(8),
            Some(8) | None => match cx.constant(*e) {
                Some(0..=0xffff_ffff) => {
                    r.size = 4;
                    dst.size_hint = Some(4);
                }
                None if cx.find_modifier_for(*e).is_none() => deferred_mov = true,
                _ => {}
            },
            _ => {
                cx.error(
                    src.span,
                    "a 64-bit register load takes a dword or qword immediate",
                );
                return None;
            }
        }
    }
    // A source-dependent mnemonic rewrite may have replaced the rows.
    let index = dispatch
        .rows
        .as_ref()
        .filter(|_| std::ptr::eq(resolved.defs, dispatch.resolved.defs));
    select(cx, bits, index, &resolved, ops, prefixes, matches);
    // MOVD and MOVQ are ordinary MMX/SSE names first. Only fall back to a
    // suffixed integer MOV when no vector row fits the actual operands.
    if matches.is_empty()
        && gnu_intel
        && matches!(mnemonic, "movd" | "movq")
        && let Some(integer) = intel_suffix_form(mnemonic)
    {
        resolved = integer;
        select(cx, bits, None, &resolved, ops, prefixes, matches);
        intel_suffix = true;
    }
    if prefixes.no_imm8s {
        matches.retain(|d| !d.ops.contains(&Op::Imm8s));
    }
    if let Some(w) = mov_width {
        matches.retain(|d| d.ops.last() == Some(&Op::Imm(w)));
    }
    if matches.is_empty() {
        report_no_match(cx, req, mnemonic, &resolved, ops);
        return None;
    }
    if intel_suffix && ops.iter().any(|op| op.reg().is_some() || op.is_mem()) {
        cx.diags.warning(
            req.mnemonic_span,
            format!("the mnemonic suffix in `{mnemonic}` is deprecated in GNU Intel syntax"),
        );
    }
    // A `{1toN}` says how long the vector is where a memory operand alone
    // cannot, as in `vcvtpd2ps (%rax){1to4}, %xmm0`. A count no row has is
    // left for the encoder to report.
    if let Some(n) = ops.iter().find_map(|o| o.decor.broadcast.map(|b| b.count))
        && matches.iter().any(|d| d.broadcast_count() == Some(n))
    {
        matches.retain(|d| d.broadcast_count() == Some(n));
    }
    // `{vex}` and `{evex}` narrow the choice to one encoding. That is the only
    // way to reach the VEX forms of AVX-VNNI and AVX-IFMA, whose mnemonics
    // AVX-512 already spells, and the only way to ask for an APX form of an
    // instruction whose legacy one is shorter. `{rex}` and `{rex2}` ask for a
    // legacy row instead, being prefixes of that encoding rather than
    // encodings of their own.
    if let Some(want) = prefixes.encoding {
        use encode::EncodingPrefix as E;
        let (name, keep): (_, fn(&Def) -> bool) = match want {
            E::Evex => ("EVEX", |d| matches!(d.enc, Enc::Evex | Enc::Apx)),
            E::Rex | E::Rex2 => ("legacy", |d| d.enc == Enc::Legacy),
            _ => ("VEX", |d| d.enc == Enc::Vex),
        };
        matches.retain(|d| keep(d));
        // REX2 can rule out the shortest form while leaving a longer
        // equivalent. For example TEST can use F6/F7 instead of A8/A9.
        if want == E::Rex2 && matches.iter().any(|d| d.rex2_ok()) {
            matches.retain(|d| d.rex2_ok());
        }
        if matches.is_empty() {
            cx.error(
                req.span,
                format!("`{mnemonic}` has no {name} encoding for these operands"),
            );
            return None;
        }
    }
    // `{nf}` exists only for the rows Intel gave a no-flags form, and asking
    // for it is also what chooses the APX encoding over the legacy one.
    if prefixes.nf {
        matches.retain(|d| d.flags & insn::APX_NF != 0);
        if matches.is_empty() {
            cx.error(
                req.span,
                format!("`{mnemonic}` has no `{{nf}}` form for these operands"),
            );
            return None;
        }
    }
    // `{dfv=...}` only means anything where the prefix holds a condition for
    // it to be compared against.
    if let Some((_, dspan)) = prefixes.dfv {
        matches.retain(|d| d.scc.is_some());
        if matches.is_empty() {
            cx.error(
                dspan,
                format!("`{mnemonic}` takes no `{{dfv=...}}` decorator"),
            );
            return None;
        }
    }

    // NASM loads a 64-bit register from a symbol with the full `movabs`
    // (64-bit immediate) form, since the address is unknown and might not fit
    // 32 bits; GNU as uses the sign-extending 32-bit form. This shows only in
    // the NASM dialect and only for a still-symbolic immediate.
    //
    // GNU as reaches for the same form for `movq $x@SIZE, %rax` in either
    // dialect: a size is unsigned, and the 32-bit form's relocation
    // sign-extends, so only the 64-bit immediate can hold one. `addq
    // $x@SIZE, %rax` has no such form to fall back on and is refused.
    // The three large-model offsets only exist for eight-byte fields.
    if bits == 64
        && (mnemonic == "mov" || mnemonic == "movq")
        && let [dst, src] = ops.as_slice()
        && let (OperandKind::Reg(r), OperandKind::Imm(e)) = (&dst.kind, &src.kind)
        && r.is_gpr()
        && r.size == 8
        && (cx
            .find_modifier_for(*e)
            .is_some_and(|m| matches!(cx.name(m), "size" | "gotoff" | "gotplt" | "pltoff"))
            || cx.dialect == crate::lexer::Dialect::Nasm && cx.constant(*e).is_none())
        && let Some(pos) = matches.iter().position(|d| d.flags & insn::IMM64 != 0)
    {
        matches.swap(0, pos);
    }

    // Stack and branch instructions have a default operand size in every
    // mode, which the rest do not; the rows long mode widened say which.
    // An explicit AT&T suffix bypasses both the Intel ambiguity
    // check and default-size selection. Avoid rescanning all rows.
    let stack = (resolved.opsize.is_none() || syntax == Syntax::Intel) && dispatch.stack;
    // `.code16gcc` widens what GCC's 32-bit code expects of the stack: the
    // pushes and pops, calls and returns, and the frame instructions. Jumps
    // and `iret` stay 16-bit.
    let gcc16 = cx.state.features & CODE16GCC != 0
        && matches!(
            mnemonic,
            "push"
                | "pop"
                | "pushf"
                | "popf"
                | "pusha"
                | "popa"
                | "call"
                | "lcall"
                | "ret"
                | "lret"
                | "retf"
                | "enter"
                | "leave"
        );
    // Neither a shift count in CL nor an I/O port in DX sizes the data.
    let unsized_operands = |def: &Def| {
        ops.iter().zip(&def.ops).all(|(o, pat)| match o.kind {
            OperandKind::Imm(_) | OperandKind::Mem(_) => o.size_hint.is_none(),
            OperandKind::Reg(_) => matches!(pat, Op::Fixed("cl") | Op::Dx),
            _ => false,
        })
    };
    // If the source leaves the operand size open, DATA16 or DATA32
    // chooses the operation itself. Just emitting 66 before the default
    // encoding would leave MOV and ALU immediates at the wrong width.
    // A register, suffix or explicit memory size already selects a row.
    if prefixes.data
        && prefixes.rex & 8 == 0
        && !gcc16
        && resolved.opsize.is_none()
        && !ops.is_empty()
        && unsized_operands(matches[0])
        && !matches.iter().any(|d| d.opsize == 0)
    {
        let size = if bits == 16 { 32 } else { 16 };
        if matches
            .iter()
            .any(|d| d.opsize == size && d.enc == Enc::Legacy && d.flags & insn::NO66 == 0)
            && resolved
                .defs
                .iter()
                .any(|d| d.opsize != size && d.ops.len() == ops.len())
        {
            matches.retain(|d| d.opsize == size);
            resolved.opsize = Some(size);
            // The selected row now supplies the prefix.
            prefixes.data = false;
            prefixes.no_optimize = true;
        }
    }
    // The extending moves always need the source's size, even where the
    // destination leaves only one.
    let extends = matches!(mnemonic, "movzx" | "movsx")
        && ops.iter().any(|o| o.is_mem() && o.size_hint.is_none());
    if syntax == Syntax::Intel && !stack && (extends || ambiguous_memory_size(bits, matches, ops)) {
        cx.error(
            req.span,
            format!("`{mnemonic}` needs the size of its memory operand, as in `dword ptr [...]`"),
        );
        return None;
    }
    // AT&T has no size keyword, so a vector instruction whose memory operand
    // could be any of several lengths — the narrowing conversions, and
    // `vfpclassps` — is spelled with an `x`, `y` or `z` on the end instead.
    if syntax == Syntax::Att
        && matches.iter().all(|d| d.enc != Enc::Legacy)
        && ambiguous_memory_size(bits, matches, ops)
    {
        cx.error(
            req.span,
            format!(
                "`{mnemonic}` needs the size of its memory operand, \
                 as in `{mnemonic}x` or `{mnemonic}y`"
            ),
        );
        return None;
    }
    // AT&T supplies a default for ambiguous scalar operands. Only warn
    // after encoding succeeds, so an invalid operand has one diagnostic.
    let warn_default = syntax == Syntax::Att
        && !stack
        && resolved.opsize.is_none()
        && !prefixes.data
        && prefixes.rex & 8 == 0
        && matches.len() > 1
        && unsized_operands(matches[0])
        && (ambiguous_memory_size(bits, matches, ops)
            || matches!(
                mnemonic,
                "in" | "out"
                    | "movs"
                    | "cmps"
                    | "lods"
                    | "stos"
                    | "scas"
                    | "ins"
                    | "outs"
                    | "smov"
                    | "scmp"
                    | "slod"
                    | "ssto"
                    | "ssca"
            )
            || bits == 64 && matches!(mnemonic, "iret" | "lret" | "retf"));
    prefer_default_size(bits, gcc16, stack, matches, &resolved);
    let target = encode::Target {
        bits,
        abi,
        gcc16_default: gcc16 && resolved.opsize.is_none(),
    };
    // An instruction with only immediates is the mode's size when it has a
    // form of that size, and an immediate that does not fit that is not a
    // reason to pick another one: `push $0xffffffff` in 64-bit code is an
    // error, not a `pushw`, and so is `lret $0x10000` in 32-bit code. A size
    // keyword names the size outright, so there is no guess left to report.
    let default_size = default_operand_size(bits, gcc16, stack);
    if resolved.opsize.is_none()
        && !ops.is_empty()
        && ops
            .iter()
            .all(|o| matches!(o.kind, OperandKind::Imm(_)) && o.size_hint.is_none())
        && matches[0].opsize != default_size
        && matches[0].opsize != 0
        && resolved
            .defs
            .iter()
            .any(|d| d.opsize == default_size && d.ops.len() == ops.len() && available(cx, bits, d))
    {
        cx.error(
            req.span,
            format!("the immediate does not fit `{mnemonic}` at the {bits}-bit mode's size"),
        );
        return None;
    }
    prefer_evex_when_required(matches, ops, rounding.is_some());
    prefer_apx_when_required(matches, ops);
    if let Some(direction) = prefixes.direction {
        prefer_direction(matches, ops, direction);
    }

    if deferred_mov {
        // Start with a zero-extending register write. Layout promotes it
        // through the sign-extended form to movabs if the final value
        // demands it. In particular, a forward EQU may be a label length.
        let zero = resolved
            .defs
            .iter()
            .find(|d| d.ops == [Op::R(4), Op::Imm(4)]);
        let signed = matches.iter().find(|d| d.ops == [Op::Rm(8), Op::Imm(4)]);
        let full = matches.iter().find(|d| d.flags & insn::IMM64 != 0);
        if let (Some(zero), Some(signed), Some(full)) = (zero, signed, full) {
            let encode = |cx: &mut AsmCtx<'_>, def, ops: &[Operand]| {
                encode::encode(cx, target, def, ops, prefixes, rounding, req.span)
            };
            let full = encode(cx, full, ops)?;
            let mut signed = encode(cx, signed, ops)?;
            if let OperandKind::Reg(r) = &mut ops[0].kind {
                r.size = 4;
            }
            ops[0].size_hint = Some(4);
            let mut zero = encode(cx, zero, ops)?;
            for fix in &mut zero.fixups {
                fix.kind = fix
                    .kind
                    .with_limits(0, i64::from(u32::MAX))
                    .link(crate::section::LinkValue::Constant);
            }
            for fix in &mut signed.fixups {
                fix.kind.link = crate::section::LinkValue::Constant;
            }
            return Some(vec![zero, signed, full]);
        }
    }

    if cx.dialect == crate::lexer::Dialect::Nasm
        && matches[0].ops.contains(&Op::Imm8s)
        && let Some(imm) = ops.iter().find(|o| matches!(o.kind, OperandKind::Imm(_)))
        && let OperandKind::Imm(e) = imm.kind
        && !imm.decor.strict
        && cx.constant(e).is_none()
        && let Some(wide) = matches.iter().find(|d| {
            d.opsize == matches[0].opsize && d.ops.iter().any(|p| matches!(p, Op::Imm(2 | 4)))
        })
    {
        // PUSH, IMUL and integer arithmetic have a sign-extending imm8
        // alternative. Only shorten a placement-independent immediate.
        // A memory operand can have a separate displacement fixup.
        let mut short = encode::encode(cx, target, matches[0], ops, prefixes, rounding, req.span)?;
        let wide = encode::encode(cx, target, wide, ops, prefixes, rounding, req.span)?;
        for fix in &mut short.fixups {
            if fix.expr == e && fix.kind.size == 1 {
                fix.kind = fix
                    .kind
                    .with_limits(-128, 127)
                    .link(crate::section::LinkValue::Constant);
            }
        }
        return Some(vec![short, wide]);
    }

    // A relative branch gets one variant per displacement width, smallest
    // first, so the layout pass can shorten it once addresses are known.
    let is_rel = matches[0]
        .ops
        .first()
        .is_some_and(|o| matches!(o, Op::Rel(_)));
    let chosen = if is_rel {
        let width = matches[0].opsize;
        let v = &mut *matches;
        v.retain(|d| d.opsize == width && matches!(d.ops.first(), Some(Op::Rel(_))));
        v.sort_by_key(|d| d.ops[0].width());
        v.dedup_by_key(|d| d.ops[0].width());
        // A wide displacement chooses the near form if there is one.
        // Loop instructions only have rel8.
        if matches!(prefixes.displacement, Some(2 | 4)) && v.len() > 1 {
            v.retain(|d| d.ops[0].width() > 1);
        }
        // `short`, `near` and a size keyword pin the displacement instead,
        // leaving the layout pass nothing to choose; a width the instruction
        // has no form for is an error rather than the next size up, since the
        // source asked for that one. The wide row writes the operand size
        // rather than its own four bytes, so in 16-bit code it is the
        // two-byte form `near` and `word` both name.
        if let Some(w) = ops[0].size_hint {
            let written = |d: &Def| {
                let w = d.ops[0].width();
                if w == 4 && bits == 16 && d.opsize == 0 {
                    2
                } else {
                    w
                }
            };
            if v.len() == 1 && written(v[0]) == 1 {
                cx.error(
                    req.span,
                    format!(
                        "`{mnemonic}` has one branch form only, so it takes neither `short` nor `near`"
                    ),
                );
                return None;
            }
            if !v.iter().any(|d| written(d) == w) {
                cx.error(
                    req.span,
                    format!("no form of `{mnemonic}` has a {w}-byte branch displacement"),
                );
                return None;
            }
            v.retain(|d| written(d) == w);
        }
        v.as_slice()
    } else {
        &matches[..1]
    };

    let mut variants = Vec::with_capacity(chosen.len());
    for def in chosen {
        variants.push(encode::encode(
            cx, target, def, ops, prefixes, rounding, req.span,
        )?);
    }

    if !is_rel && chosen[0].enc == Enc::Vex && prefixes.direction.is_none() {
        prefer_shorter_vex(cx, target, matches, ops, prefixes, &mut variants[0]);
    }
    // Validate the exact requested form first. An alternative must never
    // turn an invalid source instruction into an accepted one.
    if cx.state.features & option::OPTIMIZE != 0
        && !is_rel
        && rounding.is_none()
        && cx.dialect == crate::lexer::Dialect::Gas
    {
        // An explicitly promoted TEST is the always-true CTEST form.
        // Keep that encoding even if a byte immediate would suffice.
        let promoted_test =
            lookup == "test" && prefixes.encoding == Some(encode::EncodingPrefix::Evex);
        let mut required = prefixes;
        if promoted_test {
            required.encoding = None;
        }
        if required == Prefixes::default() {
            optimize::improve(
                cx,
                target,
                if promoted_test { "ctestt" } else { lookup },
                ops,
                &mut variants[0],
            );
        }
    }
    if mnemonic == "iret" && cx.state.features & CODE16GCC != 0 {
        cx.diags.warning(
            req.mnemonic_span,
            "`iret` defaults to 16 bits in .code16gcc",
        );
    } else if warn_default {
        cx.diags.warning(
            req.mnemonic_span,
            format!("no size suffix for `{mnemonic}`, using the default operand size"),
        );
    }
    Some(variants)
}

/// Narrows the candidates to EVEX forms when the operands need one.
///
/// Where AVX and AVX-512 both define an instruction, the VEX row comes first
/// and wins for plain operands, as it does in both reference assemblers. But
/// `xmm16`, a writemask, a broadcast or a rounding mode can only be carried by
/// EVEX; the VEX row still *matches* those operands by class, so it is set
/// aside here rather than left to fail during encoding.
///
/// When no EVEX form matched, the list is left alone, so the encoder can
/// explain what went wrong with the form that was closest.
fn prefer_evex_when_required(matches: &mut Vec<&Def>, ops: &[Operand], rounding: bool) {
    if matches.len() < 2 {
        return;
    }
    // A general register's fourth number bit is APX's business, not the
    // vector file's, and REX2 carries it on a legacy row.
    let high = |r: &reg::Reg| r.needs_evex_ext() && !r.is_gpr();
    let needs_evex = rounding
        || ops.iter().any(|o| {
            !o.decor.is_empty()
                || match &o.kind {
                    OperandKind::Reg(r) => high(r),
                    OperandKind::Mem(m) => m.index.as_ref().is_some_and(high),
                    _ => false,
                }
        });
    if !needs_evex || !matches.iter().any(|d| d.enc == Enc::Evex) {
        return;
    }
    matches.retain(|d| d.enc == Enc::Evex);
}

/// Narrows the candidates to the forms that can carry an `r16`-`r31` operand.
///
/// Such an operand is encodable either way where the instruction has a REX2
/// encoding, and GNU as prefers that: `addq %r16, %rbx` is four bytes under
/// REX2 and six under the extended EVEX prefix. Where the preferred row is out
/// of REX2's reach -- the `0F 38` map, or a VEX row, neither of which REX2
/// covers -- only an EVEX row is left, promoted or AVX-512's own.
fn prefer_apx_when_required(matches: &mut Vec<&Def>, ops: &[Operand]) {
    if matches.len() < 2 || matches[0].egpr_ok() {
        return;
    }
    let egpr = |r: &reg::Reg| r.needs_rex2();
    let needs = ops.iter().any(|o| match &o.kind {
        OperandKind::Reg(r) => egpr(r),
        OperandKind::Mem(m) => {
            m.base.as_ref().is_some_and(egpr) || m.index.as_ref().is_some_and(egpr)
        }
        OperandKind::Indirect(inner) => match &**inner {
            OperandKind::Reg(r) => egpr(r),
            OperandKind::Mem(m) => {
                m.base.as_ref().is_some_and(egpr) || m.index.as_ref().is_some_and(egpr)
            }
            _ => false,
        },
        _ => false,
    });
    if !needs || !matches.iter().any(|d| d.egpr_ok()) {
        return;
    }
    matches.retain(|d| d.egpr_ok());
}

/// True if a `{rn-sae}` or `{sae}` operand at `pos` (in Intel order) is where
/// GNU as accepts one.
///
/// In AT&T syntax it comes first, or after one immediate or one general
/// register (`vcvtsi2sd %rax, {rz-sae}, %xmm1, %xmm2`), and a general register
/// cannot be the first register written after it. Intel syntax writes it
/// after the register and memory operands and before any immediate, with at
/// most one general register behind it. llvm-mc is stricter in Intel syntax,
/// where it wants the mirror of the AT&T order.
fn rounding_in_place(ops: &[Operand], pos: usize, syntax: Syntax) -> bool {
    let gpr = |o: &Operand| o.reg().is_some_and(|r| r.is_gpr());
    let imm = |o: &Operand| matches!(o.kind, OperandKind::Imm(_));
    let (before, after) = (&ops[..pos], &ops[pos + 1..]);
    if before.iter().any(imm) {
        return false;
    }
    match syntax {
        Syntax::Att => {
            // `after` is what the source wrote before the decorator.
            let last_reg = ops.iter().rposition(|o| o.reg().is_some());
            after.len() <= 1
                && after.iter().all(|o| imm(o) || gpr(o))
                && !last_reg.is_some_and(|i| i < pos && gpr(&ops[i]))
        }
        Syntax::Intel => {
            after.iter().all(|o| imm(o) || gpr(o)) && after.iter().filter(|o| gpr(o)).count() <= 1
        }
    }
}

/// A register move or ALU operation can often put the same registers in
/// either ModRM field. NDS operands occupy vvvv regardless of direction.
/// Some short opcodes also have equivalent ModRM forms, selected by
/// asking for a direction (GNU as, "i386 Mnemonics").
fn prefer_direction(matches: &mut [&Def], ops: &[Operand], direction: Direction) {
    use Direction::{Load, Store};
    let first = matches[0];
    // When both operands name st(0), either x87 stack slot is possible.
    if first.ops == [Op::Fixed("st"), Op::St] && direction == Store {
        if let Some(pos) = matches
            .iter()
            .position(|d| d.ops == [Op::St, Op::Fixed("st")])
        {
            matches.swap(0, pos);
        }
        return;
    }
    let want_modrm = first.modrm == insn::ModRm::None
        && match first.opcode.as_slice() {
            [0x40 | 0x48 | 0x90] => true, // inc, dec, xchg
            [0x50] => direction == Load,  // push
            [0x58 | 0xb0 | 0xb8] => direction == Store && first.flags & insn::IMM64 == 0,
            [0xa0..=0xa3] => {
                let load = matches!(first.ops.last(), Some(Op::Moffs(_)));
                (direction == Load) == load
                    && ops
                        .iter()
                        .any(|o| matches!(&o.kind, OperandKind::Mem(m) if m.addr_size != 8))
            }
            [0x3c | 0x3d | 0xa8 | 0xa9] => direction == Load, // cmp, test
            [op] if op & 0xc6 == 0x04 => true,                // other ALU accumulator forms
            _ => false,
        };
    if !want_modrm && (first.modrm != insn::ModRm::Reg || ops.iter().any(Operand::is_mem)) {
        return;
    }
    let row_direction = |d: &Def| {
        d.ops.iter().find_map(|op| match op {
            Op::Rm(_) | Op::GprRm(_) | Op::Vm(..) | Op::Vr(_) => Some(Store),
            Op::R(_) if d.flags & insn::R_IN_RM != 0 => Some(Store),
            Op::R(_) | Op::V(_) => Some(Load),
            _ => None,
        })
    };
    if let Some(pos) = matches.iter().position(|d| {
        d.enc == first.enc
            && d.opsize == first.opsize
            && d.vlen == first.vlen
            && d.modrm != insn::ModRm::None
            && (want_modrm && first.opcode != [0x90] || row_direction(d) == Some(direction))
    }) {
        matches.swap(0, pos);
    }
}

/// Swaps in a later VEX form when it encodes shorter than the preferred one.
///
/// A register-to-register `vmovaps` can be written with the load opcode or the
/// store opcode, and the two put the source register in different ModRM
/// fields. When the source is `xmm8`-`xmm15` and the destination is not, only
/// the store opcode lets the extension bit ride in `R`, which the two-byte VEX
/// prefix has, rather than `B`, which it does not. GNU as and llvm-mc both
/// make that choice, so rsasm does too.
///
/// llvm-mc also swaps the two sources of a commutative operation such as
/// `vaddps` for the same reason. GNU as does not, and rsasm follows GNU as.
fn prefer_shorter_vex(
    cx: &mut AsmCtx<'_>,
    target: encode::Target,
    matches: &[&Def],
    ops: &[Operand],
    prefixes: Prefixes,
    best: &mut Variant,
) {
    // Only register operands can land in either field; with memory involved
    // the forms are not interchangeable.
    if !ops
        .iter()
        .all(|o| o.reg().is_some() || matches!(o.kind, OperandKind::Imm(_)))
    {
        return;
    }
    let first = matches[0];
    for alt in matches.iter().skip(1) {
        if alt.enc != Enc::Vex || alt.vlen != first.vlen {
            continue;
        }
        // An alternative that cannot be encoded is simply not a candidate, so
        // whatever it would have reported is discarded.
        let mark = cx.diags.len();
        let v = encode::encode(cx, target, alt, ops, prefixes, None, Span::DUMMY);
        truncate_diags(cx, mark);
        if let Some(v) = v
            && v.bytes.len() < best.bytes.len()
        {
            *best = v;
        }
    }
}

/// Drops every diagnostic recorded after the first `len`.
fn truncate_diags(cx: &mut AsmCtx<'_>, len: usize) {
    if cx.diags.len() <= len {
        return;
    }
    let kept: Vec<_> = cx.diags.take().into_iter().take(len).collect();
    for d in kept {
        cx.diags.emit(d);
    }
}

struct Dispatch {
    resolved: Resolved,
    relative: bool,
    preserve_base: bool,
    stack: bool,
    far: bool,
    rows: Option<RowIndex>,
}

impl Dispatch {
    fn new(mnemonic: &str, syntax: Syntax) -> Option<Self> {
        let resolved = resolve_mnemonic(mnemonic, syntax)?;
        Some(Self::for_rows(mnemonic, resolved))
    }

    fn for_rows(mnemonic: &str, resolved: Resolved) -> Self {
        let relative = resolved
            .defs
            .iter()
            .any(|d| d.ops.first().is_some_and(|o| matches!(o, Op::Rel(_))));
        let preserve_base = matches!(mnemonic, "bndmk" | "bndldx" | "bndstx")
            || resolved.defs.iter().any(|d| d.flags & insn::SIBMEM != 0);

        Self {
            resolved,
            relative,
            preserve_base,
            stack: resolved.defs.iter().any(|d| d.flags & DEF64 != 0),
            far: resolved.defs.iter().any(|d| d.ops == [Op::Far]),
            rows: RowIndex::new(resolved.defs),
        }
    }
}

/// The most common ALU and move mnemonics have dozens of rows. Index
/// their two-operand forms by GPR width, memory and immediate. This only
/// eliminates impossible rows. Mode, syntax, constants and all remaining
/// constraints are still checked on every use.
struct RowIndex {
    slots: [[u64; 6]; 2],
}

impl RowIndex {
    const MEMORY: usize = 4;
    const IMMEDIATE: usize = 5;

    fn gpr_slot(width: u8) -> Option<usize> {
        match width {
            1 => Some(0),
            2 => Some(1),
            4 => Some(2),
            8 => Some(3),
            _ => None,
        }
    }

    fn new(defs: &[Def]) -> Option<Self> {
        // Short tables are cheap to scan. Use one bit per row otherwise.
        if !(12..=64).contains(&defs.len()) {
            return None;
        }
        let mut rows = Self { slots: [[0; 6]; 2] };
        for (i, def) in defs.iter().enumerate() {
            if def.ops.len() != 2 {
                continue;
            }
            let bit = 1 << i;
            for (masks, op) in rows.slots.iter_mut().zip(&def.ops) {
                let slot = match *op {
                    Op::R(w) | Op::NdsR(w) | Op::GprRm(w) => Self::gpr_slot(w)?,
                    Op::Rm(w) => {
                        masks[Self::MEMORY] |= bit;
                        Self::gpr_slot(w)?
                    }
                    Op::M(_) | Op::Moffs(_) | Op::Vm(..) => Self::MEMORY,
                    Op::Fixed(name) => {
                        let r = reg::lookup(name)?;
                        if !r.is_gpr() {
                            continue;
                        }
                        Self::gpr_slot(r.size)?
                    }
                    Op::Cr | Op::Dr | Op::Tr | Op::Seg | Op::V(_) | Op::Nds(_) => continue,
                    Op::One | Op::Three => Self::IMMEDIATE,
                    op if op.is_immediate() => Self::IMMEDIATE,
                    // Keep unfamiliar patterns for the full matcher.
                    _ => {
                        for mask in masks {
                            *mask |= bit;
                        }
                        continue;
                    }
                };
                masks[slot] |= bit;
            }
        }
        Some(rows)
    }

    fn slot(op: &Operand) -> Option<usize> {
        match op.kind {
            OperandKind::Reg(r) if r.is_gpr() => Self::gpr_slot(r.size),
            OperandKind::Imm(_) => Some(Self::IMMEDIATE),
            OperandKind::Mem(_) => Some(Self::MEMORY),
            _ => None,
        }
    }

    fn candidates(&self, ops: &[Operand]) -> Option<u64> {
        let [first, second] = ops else { return None };
        Some(self.slots[0][Self::slot(first)?] & self.slots[1][Self::slot(second)?])
    }
}

/// What a mnemonic resolved to, including any width implied by an AT&T suffix.
#[derive(Clone, Copy)]
struct Resolved {
    defs: &'static [Def],
    /// Required `Def::opsize`, from a suffix such as the `l` in `movl`.
    opsize: Option<u8>,
    /// Required width of the r/m operand, for `movzbl`-style double suffixes.
    rm_width: Option<u8>,
    /// Rows to try, unconstrained, when nothing in `defs` matched. See the
    /// note on `movq` in `resolve_mnemonic`.
    fallback: &'static [Def],
    /// The suffix is on `call`, where it can name the mode's size.
    branch: bool,
}

fn suffix_width(c: u8) -> Option<u8> {
    Some(match c {
        b'b' => 1,
        b'w' => 2,
        b'l' => 4,
        b'q' => 8,
        _ => return None,
    })
}

fn resolve_mnemonic(mnemonic: &str, syntax: Syntax) -> Option<Resolved> {
    // GNU as accepts a redundant q on CMPXCHG8B even in 32-bit code.
    // It describes the memory operand and must not set REX.W (CMPXCHG16B).
    let mnemonic = match (syntax, mnemonic) {
        (Syntax::Att, "cmpxchg8bq") => "cmpxchg8b",
        _ => mnemonic,
    };
    // `movq` names two instructions in AT&T syntax: `mov` with a `q` suffix,
    // and the MMX/SSE quadword move. The GPR reading is tried first, as GNU as
    // does, and the vector rows only if it matched nothing. Intel syntax
    // tries the exact vector mnemonic first.
    if syntax == Syntax::Att
        && mnemonic == "movq"
        && let (Some(defs), Some(vector)) = (insn::lookup("mov"), insn::lookup("movq"))
    {
        return Some(Resolved {
            defs,
            opsize: Some(64),
            rm_width: None,
            fallback: vector,
            branch: false,
        });
    }

    // An exact table entry always wins, so the string instruction `movsb` is
    // never mistaken for `movs` with a `b` suffix.
    if let Some(defs) = insn::lookup(mnemonic) {
        return Some(Resolved {
            defs,
            opsize: None,
            rm_width: None,
            fallback: &[],
            branch: false,
        });
    }
    if syntax != Syntax::Att {
        return None;
    }
    let b = mnemonic.as_bytes();

    // A single source suffix leaves the destination size to its register.
    if matches!(mnemonic, "movzb" | "movzw") {
        return resolve_size_suffix("movzx", suffix_width(b[4])?);
    }
    // `movzbl`, `movswq`, `movslq`: source width then destination width.
    if b.len() == 6
        && (mnemonic.starts_with("movz") || mnemonic.starts_with("movs"))
        && let (Some(src), Some(dst)) = (suffix_width(b[4]), suffix_width(b[5]))
        && src < dst
    {
        let base = if mnemonic.starts_with("movz") {
            "movzx"
        } else if src == 4 {
            // 32-to-64 sign extension has its own opcode.
            "movsxd"
        } else {
            "movsx"
        };
        if let Some(defs) = insn::lookup(base) {
            return Some(Resolved {
                defs,
                opsize: Some(dst * 8),
                rm_width: Some(src),
                fallback: &[],
                branch: false,
            });
        }
    }

    // A single trailing size letter. Only an ASCII byte can be one, which is
    // also what makes `len - 1` a safe place to split.
    let last = *mnemonic.as_bytes().last()?;
    if !last.is_ascii() {
        return None;
    }
    let w = suffix_width(last)?;
    let stem = &mnemonic[..mnemonic.len() - 1];
    resolve_size_suffix(stem, w)
}

/// GNU as still accepts older Intel source that puts a size on the
/// mnemonic. The dword suffix is D in this syntax, never the AT&T L.
fn intel_suffix_form(mnemonic: &str) -> Option<Resolved> {
    if mnemonic == "cmpxchg8bq" {
        return resolve_mnemonic("cmpxchg8b", Syntax::Intel);
    }
    let width = match mnemonic.as_bytes().last()? {
        b'b' => 1,
        b'w' => 2,
        b'd' => 4,
        b'q' => 8,
        _ => return None,
    };
    resolve_size_suffix(&mnemonic[..mnemonic.len() - 1], width)
}

fn resolve_size_suffix(stem: &str, w: u8) -> Option<Resolved> {
    let defs = insn::lookup(stem)?;
    // `crc32b` and its siblings are already suffixed, and so is `movq`.
    // RDRAND and RDSEED take their width solely from the destination
    // register in both GNU syntaxes, despite having several operand sizes.
    if stem.starts_with("crc32") || matches!(stem, "movq" | "rdrand" | "rdseed") {
        return None;
    }
    // On the Intel-style names of the extending moves, GNU as reads the
    // suffix as the width of the source: `movsxb %al, %ecx`.
    if matches!(stem, "movzx" | "movsx") {
        return Some(Resolved {
            defs,
            opsize: None,
            rm_width: Some(w),
            fallback: &[],
            branch: false,
        });
    }
    // Normally only an instruction with multiple sizes takes a suffix:
    // `cwtl` and `lodsl` already name theirs, so `cwtll` is no instruction.
    // GCC writes `imulzuw` even though GNU as only takes IMULZU on words.
    // An AVX-512 row's size is its `EVEX.W`, which no suffix selects, unless
    // the row's `W` sizes a general register, as `vcvtusi2sd`'s does.
    let gpr_sized = |d: &Def| {
        d.ops
            .iter()
            .any(|o| matches!(o, Op::Rm(x) | Op::R(x) if *x == w))
    };
    if stem != "imulzu" && defs.iter().all(|d| d.opsize == defs[0].opsize)
        || !defs
            .iter()
            .any(|d| d.opsize == w * 8 && (d.enc != Enc::Evex || gpr_sized(d)))
    {
        return None;
    }
    Some(Resolved {
        defs,
        opsize: Some(w * 8),
        rm_width: None,
        fallback: &[],
        branch: stem == "call",
    })
}

/// One mask rejects all rows excluded by mode, syntax or dialect.
fn excluded_flags(cx: &AsmCtx<'_>, bits: u8) -> u32 {
    let mode = if bits == 64 { NO64 } else { ONLY64 };
    let syntax = match cx.state.syntax {
        Syntax::Att => INTEL_ONLY,
        Syntax::Intel => ATT_ONLY,
    };
    let dialect = if cx.dialect == crate::lexer::Dialect::Nasm {
        0
    } else {
        insn::NASM_ONLY
    };
    mode | syntax | dialect
}

fn available(cx: &AsmCtx<'_>, bits: u8, def: &Def) -> bool {
    def.flags & excluded_flags(cx, bits) == 0
}

/// Every definition that accepts `ops`, in table (preference) order.
fn select(
    cx: &mut AsmCtx<'_>,
    bits: u8,
    index: Option<&RowIndex>,
    resolved: &Resolved,
    ops: &[Operand],
    prefixes: Prefixes,
    out: &mut Vec<&'static Def>,
) {
    let defs = resolved.defs;
    out.clear();
    let excluded = excluded_flags(cx, bits);
    let mut candidates = index.and_then(|index| index.candidates(ops));
    let mut all = defs.iter();
    let rows = std::iter::from_fn(|| {
        let Some(mask) = &mut candidates else {
            return all.next();
        };
        if *mask == 0 {
            return None;
        }
        // Visit set bits in declaration order to preserve encoding priority.
        let i = mask.trailing_zeros();
        *mask &= *mask - 1;
        Some(&defs[i as usize])
    });
    for def in rows {
        if resolved.opsize.is_some_and(|want| want != def.opsize)
            || def.ops.len() != ops.len()
            || def.flags & excluded != 0
        {
            continue;
        }
        if let Some(want) = resolved.rm_width {
            let rm = def.ops.iter().find_map(|o| match o {
                Op::Rm(w) | Op::M(w) => Some(*w),
                _ => None,
            });
            if rm != Some(want) {
                continue;
            }
        }
        // XRELEASE on MOV requires a ModRM store, even for an accumulator
        // and an absolute address in 16- or 32-bit mode.
        if prefixes.hle && def.flags & insn::AUTO_MOFFS != 0 {
            continue;
        }
        // In long mode a short absolute address normally uses ModRM.
        // GNU as suppresses this shortening for `{disp32}` as well.
        if def.flags & insn::AUTO_MOFFS != 0
            && prefixes.displacement != Some(4)
            && ops.iter().any(|o| {
                let OperandKind::Mem(m) = &o.kind else {
                    return false;
                };
                m.addr_size == 8
                    && !m.force_moffs
                    && m.disp
                        .and_then(|e| cx.constant(e))
                        .is_none_or(|v| i32::try_from(v).is_ok())
            })
        {
            continue;
        }
        if def.flags & NOTACC != 0 && all_accumulator(ops) {
            continue;
        }
        if def
            .ops
            .iter()
            .zip(ops)
            .all(|(p, o)| op_matches(cx, bits, def, p, o))
        {
            out.push(def);
        }
    }
    // A relative `call` has no operand size of its own to match, but takes
    // the suffix of the mode's: `callq` in 64-bit code. Any other suffix on
    // an instruction without sizes is refused, as GNU as refuses it, and so
    // is any suffix on a direct `jmp`.
    let branch_suffix = matches!((resolved.opsize, bits), (Some(32), 32) | (Some(64), 64));
    if out.is_empty() && resolved.branch && branch_suffix {
        for def in defs {
            if def.ops.len() == ops.len()
                && def.flags & excluded == 0
                && matches!(def.ops.first(), Some(Op::Rel(_)))
                && def
                    .ops
                    .iter()
                    .zip(ops)
                    .all(|(p, o)| op_matches(cx, bits, def, p, o))
            {
                out.push(def);
            }
        }
    }
    if out.is_empty() {
        for def in resolved.fallback {
            if def.ops.len() == ops.len()
                && def.flags & excluded == 0
                && def
                    .ops
                    .iter()
                    .zip(ops)
                    .all(|(p, o)| op_matches(cx, bits, def, p, o))
            {
                out.push(def);
            }
        }
    }
    if out.len() > 1
        && cx.state.syntax == Syntax::Intel
        && let Some(hint) = immediate_size_hint(ops)
    {
        prefer_imm_size(out, hint);
    }
}

fn immediate_size_hint(ops: &[Operand]) -> Option<u8> {
    ops.iter().find_map(|o| match o.kind {
        OperandKind::Imm(_) => o.size_hint,
        _ => None,
    })
}

/// Narrows a match list to the operation size a size keyword on an immediate
/// asked for.
///
/// NASM reads `dword` before an immediate as the size of the operation rather
/// than the width of the field, so `push dword 0x20` in 16-bit code is the
/// one-byte-immediate form under an operand-size prefix, `66 6a 20`. That
/// reading only holds where the field follows the operation: `ret` counts its
/// bytes in sixteen bits whatever the mode, so `ret word 4` names that field
/// and leaves the operand size alone. A keyword whose size no remaining row
/// has is left alone too, as `mov rax, dword 1` is.
fn prefer_imm_size(matches: &mut Vec<&Def>, hint: u8) {
    let imm_width = |d: &Def| d.ops.iter().find(|o| o.is_immediate()).map(|o| o.width());
    let want = u16::from(hint) * 8;
    if matches
        .iter()
        .all(|d| imm_width(d) == imm_width(matches[0]))
        || !matches.iter().any(|d| u16::from(d.opsize) == want)
    {
        return;
    }
    matches.retain(|d| u16::from(d.opsize) == want);
}

/// True when every operand is a register and all of them are the accumulator.
fn all_accumulator(ops: &[Operand]) -> bool {
    !ops.is_empty()
        && ops
            .iter()
            .all(|o| o.reg().is_some_and(|r| r.is_gpr() && r.num == 0))
}

fn fits_unsigned_or_signed(v: i64, width: u8) -> bool {
    match width {
        1 => (-128..=255).contains(&v),
        2 => (-32768..=65535).contains(&v),
        4 => (-(1i64 << 31)..=(1i64 << 32) - 1).contains(&v),
        _ => true,
    }
}

fn op_matches(cx: &mut AsmCtx<'_>, bits: u8, def: &Def, pat: &Op, o: &Operand) -> bool {
    match *pat {
        Op::R(w) | Op::GprRm(w) => o.reg().is_some_and(|r| r.is_gpr() && r.size == w),
        Op::Rm(w) => match &o.kind {
            OperandKind::Reg(r) => r.is_gpr() && r.size == w,
            OperandKind::Mem(_) => o.size_hint.is_none_or(|h| h == w),
            _ => false,
        },
        Op::UnsizedMem => o.is_mem() && o.size_hint.is_none(),
        Op::M(w) => {
            matches!(o.kind, OperandKind::Mem(_)) && (w == 0 || o.size_hint.is_none_or(|h| h == w))
        }
        Op::Imm(_) | Op::UImm(_) | Op::Imm8u | Op::Imm8uGas | Op::Imm8uNasm => {
            let w = pat.width();
            let OperandKind::Imm(e) = &o.kind else {
                return false;
            };
            if (o.decor.strict
                || o.size_hint == Some(1) && cx.dialect == crate::lexer::Dialect::Nasm)
                && o.size_hint.is_some_and(|h| h != w && h != def.opsize / 8)
            {
                return false;
            }
            // Check a count after selecting the operation size. Dropping
            // the word and dword rows here would turn an unsuffixed
            // `shl $-1, (%eax)` into a byte shift.
            if matches!(pat, Op::Imm8u | Op::Imm8uGas)
                || cx.dialect == crate::lexer::Dialect::Nasm
                    && matches!(pat, Op::Imm(1) | Op::Imm8uNasm)
            {
                return true;
            }
            match cx.constant(*e) {
                Some(v) if matches!(pat, Op::UImm(_)) => (0..1_i64 << (8 * w)).contains(&v),
                Some(v) => {
                    if w == 4 && def.opsize == 64 {
                        // A 32-bit immediate in a 64-bit operation is
                        // sign-extended to 64 bits, so it must fit as signed.
                        (-(1i64 << 31)..(1i64 << 31)).contains(&v)
                    } else if w * 8 == def.opsize || w == 2 {
                        // An immediate as wide as the operation is truncated
                        // to it: GNU as warns and llvm-mc agrees on the
                        // bytes, so `movb $0x100, %al` stores zero. RET and
                        // ENTER keep a word across all operation sizes.
                        // Check it after selecting the stack operation.
                        true
                    } else {
                        fits_unsigned_or_signed(v, w)
                    }
                }
                // A symbolic value is relocated at whatever width the field
                // has.
                None => true,
            }
        }
        Op::Imm8s => {
            let OperandKind::Imm(e) = &o.kind else {
                return false;
            };
            if o.decor.strict || o.size_hint == Some(1) && cx.dialect == crate::lexer::Dialect::Nasm
            {
                return o.size_hint == Some(1)
                    && cx
                        .constant(*e)
                        .is_none_or(|v| fits_unsigned_or_signed(v, 1));
            }
            let Some(v) = cx.constant(*e) else {
                // NASM may learn an EQU or label difference during layout.
                // A relocation modifier always requires the wider field.
                return cx.dialect == crate::lexer::Dialect::Nasm
                    && cx.find_modifier_for(*e).is_none();
            };
            // A value that fits the operation's size is taken at that size
            // first, so a 16-bit `0xffff` is the -1 that fits a sign-extended
            // byte. GNU as also reads anything that fits 32 bits as a 32-bit
            // value, so `0xffffffff` is -1 to a 16-bit operation too.
            let v = match def.opsize {
                16 if (0..=0xffff).contains(&v) => v as i16 as i64,
                16 | 32 if (0..=0xffff_ffff).contains(&v) => v as i32 as i64,
                _ => v,
            };
            (-128..=127).contains(&v)
        }
        Op::One | Op::Three => {
            let OperandKind::Imm(e) = &o.kind else {
                return false;
            };
            if o.decor.strict && o.size_hint.is_some() {
                return false;
            }
            // NASM writes `int 3` as the two bytes it asks for.
            let nasm_int3 = *pat == Op::Three && cx.dialect == crate::lexer::Dialect::Nasm;
            !nasm_int3 && cx.constant(*e) == Some(if *pat == Op::One { 1 } else { 3 })
        }
        Op::V(k) | Op::Vr(k) | Op::Nds(k) | Op::Is4(k) => o.reg().is_some_and(|r| k.accepts(r)),
        Op::NdsR(w) => o.reg().is_some_and(|r| r.is_gpr() && r.size == w),
        Op::Vm(k, msz) => match &o.kind {
            OperandKind::Reg(r) => k.accepts(*r),
            OperandKind::Mem(_) => {
                // Under `{1toN}` an Intel size keyword names the element being
                // broadcast, not the vector.
                let w = if o.decor.broadcast.is_some() {
                    match def.tuple {
                        insn::Tuple::Hv => 4,
                        insn::Tuple::Fvw | insn::Tuple::Hvw | insn::Tuple::Qvw => 2,
                        _ if def.vex_w() => 8,
                        _ => 4,
                    }
                } else if msz == 0 {
                    k.width()
                } else {
                    msz
                };
                // Outside long mode BNDMOV transfers two dwords. Accept
                // the architectural m64 spelling and GNU as's xmmword.
                o.size_hint
                    .is_none_or(|h| h == w || (k == insn::Vk::Bnd && bits != 64 && h == 8))
            }
            _ => false,
        },
        // A vector index must be of the class this row expects, since that is
        // what tells a 128-bit gather from a 256-bit one with the same
        // destination. A GPR index or none at all is let through so the
        // encoder can say what is missing.
        Op::Vsib(k) => match &o.kind {
            OperandKind::Mem(m) => m.index.is_none_or(|i| !i.is_vector() || k.accepts(i)),
            _ => false,
        },
        Op::Fixed(name) => o.reg() == reg::lookup(name),
        Op::Seg => o.reg().is_some_and(|r| r.class == RegClass::Segment),
        Op::Cr => o.reg().is_some_and(|r| r.class == RegClass::Control),
        Op::Dr => o.reg().is_some_and(|r| r.class == RegClass::Debug),
        Op::Tr => o.reg().is_some_and(|r| r.class == RegClass::Test),
        Op::St => o.reg().is_some_and(|r| r.class == RegClass::St),
        Op::Moffs(w) => match &o.kind {
            OperandKind::Mem(m) => {
                let Some(e) = m.disp else { return false };
                // GNU as keeps @GOT in the form the linker can relax.
                m.base.is_none()
                    && m.index.is_none()
                    && !m.rip_relative
                    && o.size_hint.is_none_or(|h| h == w)
                    && (cx.dialect == crate::lexer::Dialect::Nasm
                        || encode::modifier(cx, e).as_deref() != Some("got"))
            }
            _ => false,
        },
        Op::Far => {
            matches!(o.kind, OperandKind::FarPtr { .. })
                && o.size_hint.is_none_or(|w| w == def.opsize / 8)
        }
        // Neither reference checks that a string operand names `si` or `di`:
        // the registers only give the address size.
        Op::StrSrc(w) | Op::StrDst(w) => o.is_mem() && o.size_hint.is_none_or(|h| h == w),
        Op::FarM | Op::Fword | Op::FarDword => {
            let is_mem = match &o.kind {
                OperandKind::Mem(_) => true,
                OperandKind::Indirect(inner) => matches!(**inner, OperandKind::Mem(_)),
                _ => false,
            };
            is_mem
                && match *pat {
                    Op::Fword => o.size_hint == Some(6),
                    Op::FarDword => {
                        o.size_hint == Some(4)
                            && bits != 32
                            && cx.state.syntax == Syntax::Intel
                            && cx.dialect != crate::lexer::Dialect::Nasm
                    }
                    _ => o.size_hint.is_none_or(|h| h == 6),
                }
        }
        Op::Dx => match &o.kind {
            OperandKind::Reg(r) => *r == reg::lookup("dx").expect("dx is a register"),
            // AT&T also spells the port `(%dx)`.
            OperandKind::Mem(m) => {
                m.base == reg::lookup("dx")
                    && m.index.is_none()
                    && m.disp.is_none()
                    && m.seg.is_none()
            }
            _ => false,
        },
        Op::Rel(_) => encode::rel_expr(o).is_some(),
        Op::IndirectRm(w) => {
            // In long mode a near indirect branch uses a 64-bit target.
            if cx.dialect == crate::lexer::Dialect::Nasm && bits == 64 && w != 8 {
                return false;
            }
            // AT&T marks indirect branches with `*`; Intel does not.
            // Without it GNU as still reads an address in parentheses as
            // one, with a warning, but a bare address is a direct target.
            let explicit = matches!(o.kind, OperandKind::Indirect(_));
            let bracketed = matches!(&o.kind, OperandKind::Mem(m) if m.bracketed);
            if !explicit && cx.state.syntax == Syntax::Att && !bracketed {
                return false;
            }
            match encode::indirect_inner(o) {
                Some(inner) => match inner.kind {
                    OperandKind::Reg(r) => r.is_gpr() && r.size == w,
                    OperandKind::Mem(_) => o.size_hint.is_none_or(|h| h == w),
                    _ => false,
                },
                None => false,
            }
        }
    }
}

/// Resolves an operand size the source never pinned down.
///
/// `mov $1, (%rax)` could store one, two, four or eight bytes, and `push $1`
/// or `pushf` could push two, four or eight. GNU as picks the mode's default
/// operand size — 16 bits in 16-bit mode, 32 in 32- and 64-bit mode, except
/// for the stack and branch instructions long mode widened to 64 — and
/// existing sources rely on that, so rsasm does the same rather than
/// rejecting the line. NASM-dialect input should insist on an explicit size
/// instead; that belongs with the NASM front end, not here.
///
/// `.code16gcc` makes the stack instructions default to 32 bits as well.
fn prefer_default_size(
    bits: u8,
    gcc16: bool,
    stack: bool,
    matches: &mut [&Def],
    resolved: &Resolved,
) {
    let first = matches[0];
    // A row with no operand size, such as a relative branch that also reads
    // as an indirect one through memory, is preferred as it stands, except
    // where `.code16gcc` asks for a 32-bit call.
    if resolved.opsize.is_some()
        || first.opsize == 0 && !(gcc16 && bits == 16)
        || matches.iter().all(|d| d.opsize == first.opsize)
    {
        return;
    }
    let default_size = default_operand_size(bits, gcc16, stack);
    if let Some(pos) = matches.iter().position(|d| d.opsize == default_size) {
        matches[..=pos].rotate_right(1);
    }
}

/// The operand size an instruction has when nothing in the source names one.
fn default_operand_size(bits: u8, gcc16: bool, stack: bool) -> u8 {
    match bits {
        64 if stack => 64,
        16 if !gcc16 => 16,
        _ => 32,
    }
}

/// Folds the label differences in an operand's expressions; see
/// [`crate::arch::fold_differences`].
fn fold_operand(cx: &mut AsmCtx<'_>, o: &mut Operand) {
    let fold = |cx: &mut AsmCtx<'_>, e: &mut ExprRef| {
        if cx.constant(*e).is_none() {
            *e = crate::arch::fold_differences(cx, *e);
        }
    };
    match &mut o.kind {
        OperandKind::Imm(e) | OperandKind::Rel(e) => fold(cx, e),
        OperandKind::Mem(m) => {
            if let Some(e) = &mut m.disp {
                fold(cx, e);
            }
        }
        OperandKind::FarPtr { seg, off } => {
            fold(cx, seg);
            fold(cx, off);
        }
        _ => {}
    }
}

/// True when an unsized memory operand leaves more than one width possible.
///
/// GNU as's Intel syntax refuses `add [eax], 1` and `fld [eax]` for want of a
/// `dword ptr`, where its AT&T syntax only warns and takes a default.
fn ambiguous_memory_size(bits: u8, matches: &[&Def], ops: &[Operand]) -> bool {
    if matches.len() < 2 {
        return false;
    }
    let Some(slot) = ops.iter().position(|o| o.is_mem() && o.size_hint.is_none()) else {
        return false;
    };
    let width = |d: &Def| match d.ops[slot] {
        Op::Rm(w) | Op::M(w) | Op::Moffs(w) | Op::IndirectRm(w) | Op::StrSrc(w) | Op::StrDst(w) => {
            w
        }
        v @ Op::Vm(..) => v.width(),
        _ => 0,
    };
    // A 64-bit operation outside long mode is no rival.
    let mut usable = matches.iter().filter(|d| {
        // A VEX or EVEX `W1` is no 64-bit operation unless it sizes a
        // general register, as `vcvtsi2sd`'s does.
        let vector_w =
            d.enc != Enc::Legacy && !d.ops.iter().any(|o| matches!(o, Op::Rm(_) | Op::R(_)));
        bits == 64 || d.opsize != 64 || d.flags & DEF64 != 0 || vector_w
    });
    let Some(first) = usable.next().map(|d| width(d)) else {
        return false;
    };
    usable.any(|d| width(d) != first)
}

fn report_no_match(
    cx: &mut AsmCtx<'_>,
    req: &InsnRequest<'_>,
    mnemonic: &str,
    resolved: &Resolved,
    ops: &[Operand],
) {
    let defs = resolved.defs;
    let bits = cx.state.bits;
    // Something that would have matched in another mode or syntax is worth
    // saying so about.
    let elsewhere = defs.iter().find(|def| {
        def.ops.len() == ops.len()
            && !available(cx, bits, def)
            && resolved.opsize.is_none_or(|w| def.opsize == w)
            && def
                .ops
                .iter()
                .zip(ops)
                .all(|(p, o)| op_matches(cx, bits, def, p, o))
    });
    if let Some(def) = elsewhere {
        let msg = if def.flags & NO64 != 0 && bits == 64 {
            format!("`{mnemonic}` with these operands is not available in 64-bit mode")
        } else if def.flags & ONLY64 != 0 && bits != 64 {
            format!("`{mnemonic}` with these operands is only available in 64-bit mode")
        } else {
            format!("`{mnemonic}` with these operands is not available in this syntax")
        };
        cx.error(req.span, msg);
        return;
    }
    let arities: Vec<usize> = {
        let mut v: Vec<usize> = defs.iter().map(|d| d.ops.len()).collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    if !arities.contains(&ops.len()) {
        let want: Vec<String> = arities.iter().map(|n| n.to_string()).collect();
        cx.error(
            req.span,
            format!(
                "`{mnemonic}` takes {} operand(s), but {} were given",
                want.join(" or "),
                ops.len()
            ),
        );
        return;
    }
    let described: Vec<String> = ops.iter().map(|o| o.describe()).collect();
    cx.error(
        req.span,
        format!("no form of `{mnemonic}` accepts {}", described.join(", ")),
    );
}

/// True if `name` is a register, used by the generic parser to avoid treating
/// register names as symbols.
#[allow(dead_code)]
pub fn is_register(name: &str) -> bool {
    reg::is_register(name)
}

/// Convenience for tests and for the `--print-encoding` debug output.
#[allow(dead_code)]
pub fn describe_span(span: Span) -> String {
    format!("{span:?}")
}
