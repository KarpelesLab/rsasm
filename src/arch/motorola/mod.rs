//! Motorola's big-endian, byte-aligned 8-bit processors. An instruction's
//! variable-length addressing modes are ordinary layout variants. This lets
//! forward labels, even those following an ORG, select the smaller form.
mod early;
mod hc12;
mod hc12_index;
mod index;
mod konami;
mod nine;
mod operand;

use super::retro::common::{bad_operands, unknown};
use crate::arch::{
    ArchState, Architecture, AsmCtx, BareWord, CommentSyntax, Endian, InsnRequest, Syntax,
};
use crate::lexer::{Dialect, LexConfig};
use crate::section::Variant;
use operand::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cpu {
    M6800,
    M6801,
    M6803,
    Hc11,
    Hc12,
    M6809,
    Hd6309,
    Turbo9,
    Konami,
    KonamiExt,
}

use Cpu::*;

const TARGETS: &[(Cpu, &str, &[&str])] = &[
    (M6800, "6800", &["m6800", "mc6800", "6802", "6808"]),
    (M6801, "6801", &["m6801", "mc6801"]),
    (M6803, "6803", &["m6803", "mc6803"]),
    (Hc11, "68hc11", &["hc11", "m68hc11", "mc68hc11"]),
    (Hc12, "68hc12", &["hc12", "m68hc12", "mc68hc12", "cpu12"]),
    (M6809, "6809", &["m6809", "mc6809", "6809e"]),
    (Hd6309, "6309", &["hd6309", "h6309", "6309e"]),
    (Turbo9, "turbo9", &["turbo-9"]),
    (Konami, "konami2", &["konami-2", "052001"]),
    (
        KonamiExt,
        "konami2ext",
        &["konami-2ext", "052526", "053248"],
    ),
];

pub(super) fn names() -> impl Iterator<Item = &'static str> {
    TARGETS.iter().map(|t| t.1)
}

pub(super) fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let (cpu, _, _) = TARGETS
        .iter()
        .find(|(_, n, aliases)| name == *n || aliases.contains(&name))?;
    Some(Box::new(*cpu))
}

fn is_mnemonic(name: &str) -> bool {
    // Include instructions of the other family members. An unsupported
    // mnemonic in the first column must not silently become a label.
    matches!(
        name,
        "fcb" | "fcc" | "fdb" | "rmb" | "dc.b" | "dc.w" | "dc.l" | "ds.b" | "direct"
    ) || early::is_mnemonic(name)
        || hc12::is_mnemonic(name)
        || nine::is_mnemonic(name)
        || konami::is_mnemonic(name)
}

impl crate::arch::sealed::Sealed for Cpu {}

impl Architecture for Cpu {
    fn name(&self) -> &'static str {
        TARGETS.iter().find(|t| t.0 == *self).unwrap().1
    }
    fn aliases(&self) -> &'static [&'static str] {
        TARGETS.iter().find(|t| t.0 == *self).unwrap().2
    }
    fn endian(&self) -> Endian {
        Endian::Big
    }
    fn pointer_bytes(&self, _: &ArchState) -> u8 {
        2
    }
    fn gas_address_bytes(&self) -> u8 {
        // BFD describes the banked HC12 address space with 32 bits.
        if matches!(self, Hc12) { 4 } else { 2 }
    }
    fn initial_state(&self) -> ArchState {
        ArchState {
            bits: 16,
            syntax: Syntax::Att,
            features: 0,
            cpu_features: [0; 3],
            intel_register_prefix: false,
            used: 0,
            private: 0,
        }
    }
    fn supports_syntax(&self, syntax: Syntax) -> bool {
        syntax == Syntax::Att
    }
    fn elf_machine(&self) -> u16 {
        match self {
            Hc11 => 70,
            Hc12 => 53,
            _ => 0,
        }
    }
    fn elf_flags(&self, _: &ArchState) -> u32 {
        // GNU's 16-bit int and 64-bit double ABI (E_M68HC11_F64).
        if matches!(self, Hc11 | Hc12) { 2 } else { 0 }
    }
    // Both processors share the definitions in include/elf/m68hc11.h.
    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32> {
        if !matches!(self, Hc11 | Hc12) {
            return None;
        }
        Some(match (size, pcrel) {
            (1, false) => 1,
            (1, true) => 4,
            (2, false) => 5,
            (4, false) => 6,
            (2, true) => 8,
            _ => return None,
        })
    }
    fn implicit_reloc(
        &self,
        k: &crate::section::FixupKind,
        selector: Option<crate::expr::UnOp>,
    ) -> Option<u32> {
        if selector.is_some()
            || k.accepts.is_some()
            || !matches!(k.encoding, crate::section::FieldEncoding::Whole)
            || matches!(k.limits, Some((lo, _)) if !k.pcrel && lo > 0)
        {
            return None;
        }
        self.data_reloc(k.size, k.pcrel)
    }
    fn pcrel_number_is_address(&self) -> bool {
        true
    }
    fn nop_fill(&self, _: &ArchState, len: u64) -> Vec<u8> {
        let nop = match self {
            M6809 | Hd6309 | Turbo9 => 0x12,
            Konami | KonamiExt => 0xae,
            Hc12 => 0xa7,
            _ => 0x01,
        };
        vec![nop; len as usize]
    }
    fn comments(&self) -> CommentSyntax {
        CommentSyntax {
            anywhere: &[";"],
            line_start: &["*"],
        }
    }
    fn tune_lexer(&self, config: &mut LexConfig) {
        config.number_prefixes = vec![('$', 16), ('%', 2), ('@', 8)];
    }
    fn default_dialect(&self) -> Dialect {
        Dialect::EightBit
    }
    fn mnemonics(&self) -> Option<fn(&str) -> bool> {
        Some(is_mnemonic)
    }
    fn bare_word(&self, word: &str) -> Option<BareWord> {
        Some(match word {
            "fcb" | "fcc" | "dc.b" => BareWord::Data(1),
            "fdb" | "dc.w" => BareWord::Data(2),
            "dc.l" => BareWord::Data(4),
            "rmb" | "ds.b" => BareWord::Directive(".space"),
            "addr" => BareWord::Instruction,
            "direct" => BareWord::Direct,
            "setdp" => BareWord::Directive(".setdp"),
            _ => return None,
        })
    }
    fn directive(
        &self,
        cx: &mut AsmCtx<'_>,
        name: &str,
        cur: &mut crate::cursor::Cursor<'_>,
    ) -> bool {
        if name != ".setdp" || !matches!(self, M6809 | Hd6309 | Turbo9 | Konami | KonamiExt) {
            return false;
        }
        let Some(e) = cx.expr_parser().parse(cur) else {
            return true;
        };
        match cx.constant(e) {
            Some(n @ 0..=255) => cx.state.private = (n as u64) << 8,
            Some(n @ 0..=65535) if n & 255 == 0 => cx.state.private = n as u64,
            _ => cx.error(
                cx.exprs.span(e),
                "expected a direct page number or a page-aligned 16-bit address",
            ),
        }
        true
    }
    fn assemble(&self, cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>> {
        let name = cx.name(insn.mnemonic).to_ascii_lowercase();
        match self {
            M6809 | Hd6309 | Turbo9 => nine::assemble(*self, cx, insn, &name),
            Konami | KonamiExt => konami::assemble(*self, cx, insn, &name),
            Hc12 => hc12::assemble(cx, insn, &name),
            _ => early::assemble(*self, cx, insn, &name),
        }
    }
}

/// The low nibble shared by the memory and accumulator read/modify/write
/// families. Slot E is JMP in the memory forms only.
fn unary(name: &str) -> Option<u16> {
    Some(match name {
        "neg" => 0x0,
        "com" => 0x3,
        "lsr" => 0x4,
        "ror" => 0x6,
        "asr" => 0x7,
        "asl" | "lsl" => 0x8,
        "rol" => 0x9,
        "dec" => 0xa,
        "inc" => 0xc,
        "tst" => 0xd,
        "clr" => 0xf,
        _ => return None,
    })
}

fn accumulator(name: &str) -> Option<u16> {
    if let Some(stem) = name.strip_suffix('a') {
        return Some(0x40 | unary(stem)?);
    }
    Some(0x50 | unary(name.strip_suffix('b')?)?)
}

/// The arithmetic rows have the same low nibble on all these processors.
fn alu(name: &str) -> Option<u16> {
    let (base, stem) = if let Some(stem) = name.strip_suffix('a') {
        (0x80, stem)
    } else {
        (0xc0, name.strip_suffix('b')?)
    };
    Some(
        base | match stem {
            "sub" => 0,
            "cmp" => 1,
            "sbc" => 2,
            "and" => 4,
            "bit" => 5,
            "lda" | "ld" => 6,
            "sta" | "st" => 7,
            "eor" => 8,
            "adc" => 9,
            "ora" | "or" => 10,
            "add" => 11,
            _ => return None,
        },
    )
}

fn branch(name: &str) -> Option<u16> {
    Some(match name {
        "bra" => 0x20,
        "brn" => 0x21,
        "bhi" => 0x22,
        "bls" => 0x23,
        "bcc" | "bhs" => 0x24,
        "bcs" | "blo" => 0x25,
        "bne" => 0x26,
        "beq" => 0x27,
        "bvc" => 0x28,
        "bvs" => 0x29,
        "bpl" => 0x2a,
        "bmi" => 0x2b,
        "bge" => 0x2c,
        "blt" => 0x2d,
        "bgt" => 0x2e,
        "ble" => 0x2f,
        _ => return None,
    })
}
