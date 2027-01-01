//! The 8-bit families: Zilog Z80, MOS 6502, Intel 8080 and Intel 8051.
//!
//! These backends share a problem shape: byte
//! streams with 8-bit opcodes and little-endian 16-bit operands, no fixed
//! instruction width, and typically a 64 KiB address space. The Z80 and the 8080 also
//! share their *opcode* values — the 8080 set is the Z80 main page minus the
//! `EX AF,AF'`/`DJNZ`/`JR` corners — so [`i8080`] builds Intel mnemonics on top
//! of the tables in [`z80`] rather than repeating the bytes.
//!
//! Use a flat image when every symbol has a final address or
//! [VOBJ](crate::output::vobj) to produce a relocatable module.
//!
//! ## Syntax
//!
//! Source is read in the 8-bit dialect unless another is asked for:
//! `lda #$12` and `lda (ptr),y` as cc65's ca65 reads them, `ld a,(ix+5)` and
//! `ex af,af'` as GNU as and vasm read Zilog source, `MVI A,12H` and `MOV
//! A,#12H` as the Macro Assembler AS reads Intel's. That dialect's
//! directives and the rules where those assemblers disagree are described
//! in the crate's `dialect` module; each backend was checked against its
//! reference in `tools/xas-diff`.
//!
//! In the GNU dialect the Z80 is lexed as GNU as for the Z80 lexes it: `;`
//! comments, `$12` and `12H` numbers. There is no GNU as for the other two,
//! and there the GNU lexer's `#` comment makes `lda #$12` unwritable, so the
//! 6502 backend accepts `$` as the immediate marker too (`lda $0x12`). See
//! [`mos6502`] for the details.

pub mod common;
pub mod i8080;
pub mod mcs51;
pub mod mos6502;
pub mod z80;

use crate::arch::{ArchState, Architecture, AsmCtx, CommentSyntax, Endian, InsnRequest, Syntax};
use crate::section::Variant;

use Retro::*;

// Keep the command-line names, lookup aliases and reported identities together.
macro_rules! targets {
    ($($cpu:ident => $name:literal $(| $alias:literal)*,)+) => {
        pub const NAMES: &[&str] = &[$($name,)+];

        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Retro { $($cpu,)+ }

        pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
            Some(Box::new(match name {
                $($name $(| $alias)* => $cpu,)+
                _ => return None,
            }))
        }

        impl Retro {
            fn identity(self) -> (&'static str, &'static [&'static str]) {
                match self {
                    $($cpu => ($name, &[$($alias,)*]),)+
                }
            }
        }
    }
}

targets! {
    Z80 => "z80" | "zilog-z80",
    Gb => "gbz80" | "sm83" | "lr35902" | "gb",
    Z180 => "z180" | "64180" | "hd64180",
    R2 => "rcm2k" | "rcm2" | "rcm2000" | "r2k" | "rabbit2000",
    R3 => "rcm3k" | "rcm3" | "rcm3000" | "rcm3000a" | "r3k" | "rabbit3000",
    R4 => "rcm4k" | "rcm4" | "rcm4000" | "r4k" | "rabbit4000",
    Mos6502 => "6502" | "mos6502" | "m6502",
    Sc02 => "65sc02",
    Rc02 => "r65c02",
    C02 => "65c02" | "wdc02" | "w65c02",
    Ce02 => "65ce02" | "csg65ce02",
    Csg4510 => "4510" | "csg4510",
    Mega65 => "45gs02" | "mega65",
    Dtv => "6502dtv" | "dtv" | "dtv02" | "65dtv02",
    HuC6280 => "huc6280" | "hu6280" | "6280",
    W802 => "65802" | "65c802" | "w65c802" | "802",
    W816 => "65816" | "65c816" | "w65c816" | "816",
    I8080 => "i8080" | "8080" | "intel-8080",
    I8085 => "i8085" | "8085" | "intel-8085",
    Mcs51 => "8051" | "i8051" | "mcs51" | "mcs-51",
    Mcs52 => "8052" | "i8052" | "mcs52" | "mcs-52",
}

impl crate::arch::sealed::Sealed for Retro {}

impl Architecture for Retro {
    fn name(&self) -> &'static str {
        self.identity().0
    }

    fn aliases(&self) -> &'static [&'static str] {
        self.identity().1
    }

    fn endian(&self) -> Endian {
        Endian::Little
    }

    fn pointer_bytes(&self, _state: &ArchState) -> u8 {
        if matches!(self, W802 | W816) { 3 } else { 2 }
    }

    fn initial_state(&self) -> ArchState {
        ArchState {
            bits: if matches!(self, W802 | W816) { 24 } else { 16 },
            // These assemblers never had two operand syntaxes to choose
            // between; `Att` is simply the default the core starts from.
            syntax: Syntax::Att,
            features: 0,
            cpu_features: [0; 3],
            intel_register_prefix: false,
            used: 0,
            private: if *self == HuC6280 { 0x2000 } else { 0 },
        }
    }

    fn supports_syntax(&self, syntax: Syntax) -> bool {
        // Only one operand grammar exists per machine, so a `.intel_syntax`
        // carried over from an x86 part of the file must not silently change
        // how these operands are read.
        syntax == Syntax::Att
    }

    fn elf_machine(&self) -> u16 {
        match self {
            Z80 | Z180 | Gb => 220, // EM_Z80
            _ => 0,
        }
    }

    fn local_common(&self) -> crate::arch::LocalCommon {
        // The Z80 ELF toolchain packs .lcomm regardless of object size.
        match self {
            Z80 | Z180 | Gb => crate::arch::LocalCommon::PACKED,
            _ => crate::arch::LocalCommon::GNU,
        }
    }

    // GNU Z80 ELF ABI, include/elf/z80.h. The low byte of e_flags
    // identifies the ISA. Rabbit and Intel have no defined subtype.
    fn elf_flags(&self, _: &ArchState) -> u32 {
        match self {
            Z80 => 1,
            Z180 => 2,
            Gb => 5,
            _ => 0,
        }
    }

    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        if self.elf_machine() == 0 {
            return None;
        }
        Some(match (size, pcrel) {
            (1, false) => 1, // R_Z80_8
            (1, true) => 3,  // R_Z80_8_PCREL
            (2, false) => 4,
            (3, false) => 5,
            (4, false) => 6,
            _ => return None,
        })
    }

    fn implicit_reloc(
        &self,
        k: &crate::section::FixupKind,
        selector: Option<crate::expr::UnOp>,
    ) -> Option<u32> {
        use crate::expr::UnOp::*;
        if self.elf_machine() == 0
            || k.accepts.is_some()
            || !matches!(k.encoding, crate::section::FieldEncoding::Whole)
        {
            return None;
        }
        match (k.size, k.pcrel, selector) {
            (1, false, None) if k.signed => Some(2), // R_Z80_8_DIS
            (1, false, Some(Low)) => Some(7),
            (1, false, Some(High)) => Some(8),
            (1, false, Some(Bank)) => Some(9),
            (2, false, Some(LowW)) => Some(11),
            (2, false, Some(HighW)) => Some(12),
            (_, _, None) => self.data_reloc(k.size, k.pcrel),
            _ => None,
        }
    }

    /// `JR 110H` jumps to address 0x110: with no object for a number to be
    /// an offset into, it can only be an address.
    fn pcrel_number_is_address(&self) -> bool {
        true
    }

    fn nop_fill(&self, _state: &ArchState, len: u64) -> Vec<u8> {
        // Padding inside a code section has to be executable, so it is the
        // machine's real no-op rather than zero. On the 6502 zero is `BRK`.
        let nop = match self {
            Z80 | Gb | Z180 | R2 | R3 | R4 | I8080 | I8085 | Mcs51 | Mcs52 => 0x00,
            Mos6502 | Sc02 | Rc02 | C02 | Ce02 | Csg4510 | Mega65 | Dtv | HuC6280 | W802 | W816 => {
                0xea
            }
        };
        vec![nop; len as usize]
    }

    fn comments(&self) -> CommentSyntax {
        match self {
            // GNU as for the Z80 comments with `;`, and with `#` only in the
            // first column, where it is also a C preprocessor line marker.
            // The 8051 is the same shape: `;` comments, and `#` is the
            // immediate marker everywhere but the first column.
            Z80 | Gb | Z180 | R2 | R3 | R4 | Mcs51 | Mcs52 => CommentSyntax {
                anywhere: &[";"],
                line_start: &["#"],
            },
            _ => CommentSyntax::HASH,
        }
    }

    fn tune_lexer(&self, cfg: &mut crate::lexer::LexConfig) {
        // GNU as for the Z80 also reads `$12` and `%1010`, `12H`-style
        // suffixes, and `AF'`; a lowercase `b` after digits stays a local
        // label reference, as it does there.
        if let Z80 | Gb | Z180 | R2 | R3 | R4 | Mcs51 | Mcs52 = self {
            cfg.radix_suffix = true;
            cfg.number_prefixes = vec![('$', 16), ('%', 2)];
            cfg.primed_af = matches!(self, Z80 | Gb | Z180 | R2 | R3 | R4);
        }
    }

    fn default_dialect(&self) -> crate::lexer::Dialect {
        // Conventional 8-bit source is what people have for these machines;
        // see the module comment.
        crate::lexer::Dialect::EightBit
    }

    fn mnemonics(&self) -> Option<fn(&str) -> bool> {
        Some(match self {
            Z80 => z80::is_mnemonic,
            Gb => z80::gb::is_mnemonic,
            R2 => |n| z80::rabbit::is_mnemonic(R2, n),
            R3 => |n| z80::rabbit::is_mnemonic(R3, n),
            R4 => |n| z80::rabbit::is_mnemonic(R4, n),
            Z180 => z80::z180::is_mnemonic,
            I8085 => i8080::is_8085_mnemonic,
            Mos6502 => mos6502::is_mnemonic,
            Sc02 => |n| mos6502::has_mnemonic(Sc02, n),
            Rc02 => |n| mos6502::has_mnemonic(Rc02, n),
            C02 => |n| mos6502::has_mnemonic(C02, n),
            Ce02 => |n| mos6502::has_mnemonic(Ce02, n),
            Csg4510 => |n| mos6502::has_mnemonic(Csg4510, n),
            Mega65 => |n| mos6502::has_mnemonic(Mega65, n),
            Dtv => |n| mos6502::has_mnemonic(Dtv, n),
            HuC6280 => |n| mos6502::has_mnemonic(HuC6280, n),
            W802 | W816 => |n| mos6502::has_mnemonic(W816, n),
            Retro::I8080 => i8080::is_mnemonic,
            Retro::Mcs51 | Retro::Mcs52 => mcs51::is_mnemonic,
        })
    }

    fn primed_registers(&self) -> &'static [&'static str] {
        match self {
            R2 | R3 | R4 => z80::rabbit::PRIMED,
            _ => &[],
        }
    }

    fn equates(&self) -> &'static [&'static str] {
        match self {
            Retro::Mcs51 | Retro::Mcs52 => mcs51::EQUATES,
            _ => &[],
        }
    }

    fn prelude(&self, dialect: crate::lexer::Dialect) -> String {
        match self {
            Retro::Mcs51 => mcs51::prelude(dialect),
            Retro::Mcs52 => mcs51::prelude_for(dialect, true),
            _ => String::new(),
        }
    }

    fn relaxation(&self) -> crate::arch::Relaxation {
        // AS sizes the 8051's generic `JMP` and `CALL` afresh on every pass;
        // see [`mcs51`]. The others keep the default.
        match self {
            Retro::Mcs51 | Retro::Mcs52 => crate::arch::Relaxation::Shrinking,
            _ => crate::arch::Relaxation::FromLastPass,
        }
    }

    fn intel_word_operators(&self) -> bool {
        matches!(self, I8080 | I8085)
    }

    fn bit_addressing(&self) -> bool {
        // Only the MCS-51 numbers bit addresses, so only there does `P1.3`
        // mean one; see [`mcs51`].
        matches!(self, Retro::Mcs51 | Retro::Mcs52)
    }

    fn directive(
        &self,
        cx: &mut AsmCtx<'_>,
        name: &str,
        cur: &mut crate::cursor::Cursor<'_>,
    ) -> bool {
        matches!(self, W802 | W816) && mos6502::wdc::directive(cx, name, cur)
    }

    fn assemble(&self, cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        let mnemonic = cx.name(insn.mnemonic).to_ascii_lowercase();
        match self {
            Z80 => z80::assemble(cx, insn, &mnemonic),
            Gb => z80::gb::assemble(cx, insn, &mnemonic),
            R2 | R3 | R4 => z80::rabbit::assemble(*self, cx, insn, &mnemonic),
            Z180 => z80::z180::assemble(cx, insn, &mnemonic),
            I8085 => i8080::assemble_8085(cx, insn, &mnemonic),
            Mos6502 | Sc02 | Rc02 | C02 | Ce02 | Csg4510 | Mega65 | Dtv | HuC6280 | W802 | W816 => {
                mos6502::assemble_for(*self, cx, insn, &mnemonic)
            }
            Retro::I8080 => i8080::assemble(cx, insn, &mnemonic),
            Retro::Mcs51 | Retro::Mcs52 => mcs51::assemble(cx, insn, &mnemonic),
        }
    }
}
