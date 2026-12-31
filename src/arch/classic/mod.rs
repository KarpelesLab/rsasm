//! Flat image backends. Operand expressions, including forward references,
//! pass through the normal layout and fixup machinery.
mod jaguar;
mod pdp11;
mod spc700;
mod sweet16;
mod tr3200;
mod unsp;

use super::retro::common::{bad_operands, expr_of, operands, sole_ident, span_of};
use super::{ArchState, Architecture, AsmCtx, CommentSyntax, Endian, InsnRequest, Syntax};
use crate::expr::ExprRef;
use crate::lexer::{Dialect, LexConfig, Punct, Token};
use crate::section::{Fixup, FixupKind, Variant};
use crate::source::Span;

type Encoding = Option<Vec<Variant>>;
type Encoder = fn(&mut AsmCtx<'_>, &InsnRequest<'_>, &str) -> Encoding;

#[derive(Copy, Clone)]
pub(super) struct Target {
    pub(super) name: &'static str,
    aliases: &'static [&'static str],
    endian: Endian,
    bytes: u8,
    alignment: u8,
    padding: &'static [u8],
    encode: Encoder,
    mnemonic: Option<fn(&str) -> bool>,
}

pub(super) const TARGETS: &[Target] = &[
    Target {
        name: "unsp",
        alignment: 2,
        aliases: &[
            "unsp1.0",
            "unsp10",
            "unsp-1.0",
            "unsp-v1.0",
            "sunplus",
            "µnsp",
            "μnsp",
        ],
        endian: Endian::Little,
        bytes: 4,
        padding: &[0x65, 0xf1],
        encode: unsp::encode,
        mnemonic: None,
    },
    Target {
        name: "unsp11",
        alignment: 2,
        aliases: &["unsp1.1", "unsp-1.1", "unsp-v1.1"],
        endian: Endian::Little,
        bytes: 4,
        padding: &[0x65, 0xf1],
        encode: unsp::encode,
        mnemonic: None,
    },
    Target {
        name: "spc700",
        alignment: 1,
        aliases: &["spc-700", "sony-spc700", "smp"],
        endian: Endian::Little,
        bytes: 2,
        padding: &[0],
        encode: spc700::encode,
        mnemonic: Some(spc700::known),
    },
    Target {
        name: "pdp11",
        alignment: 2,
        aliases: &["pdp-11", "dec-pdp11"],
        endian: Endian::Little,
        bytes: 2,
        padding: &[0xa0, 0],
        encode: pdp11::encode,
        mnemonic: None,
    },
    Target {
        name: "jaguar-gpu",
        alignment: 2,
        aliases: &["jaguar", "jagrisc", "jaggpu", "jaguar_gpu", "tom"],
        endian: Endian::Big,
        bytes: 4,
        padding: &[0xe4, 0],
        encode: |cx, i, m| jaguar::encode(cx, i, m, false),
        mnemonic: None,
    },
    Target {
        name: "jaguar-dsp",
        alignment: 2,
        aliases: &["jagdsp", "jaguar_dsp", "jerry"],
        endian: Endian::Big,
        bytes: 4,
        padding: &[0xe4, 0],
        encode: |cx, i, m| jaguar::encode(cx, i, m, true),
        mnemonic: None,
    },
    Target {
        name: "tr3200",
        alignment: 4,
        aliases: &[],
        endian: Endian::Little,
        bytes: 4,
        padding: &[0, 0, 0, 0],
        encode: tr3200::encode,
        mnemonic: None,
    },
    Target {
        name: "sweet16",
        alignment: 1,
        aliases: &["sweet-16"],
        endian: Endian::Little,
        bytes: 2,
        padding: &[0x01, 0],
        encode: sweet16::encode,
        mnemonic: Some(sweet16::known),
    },
];

pub(super) fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let t = TARGETS
        .iter()
        .find(|t| name == t.name || t.aliases.contains(&name))?;
    Some(Box::new(*t))
}

impl crate::arch::sealed::Sealed for Target {}

impl Architecture for Target {
    fn name(&self) -> &'static str {
        self.name
    }
    fn aliases(&self) -> &'static [&'static str] {
        self.aliases
    }
    fn endian(&self) -> Endian {
        self.endian
    }
    fn pointer_bytes(&self, _: &ArchState) -> u8 {
        self.bytes
    }
    fn initial_state(&self) -> ArchState {
        ArchState {
            bits: self.bytes * 8,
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
        0
    }
    fn data_reloc(&self, _: u8, _: bool) -> Option<u32> {
        None
    }
    fn pcrel_number_is_address(&self) -> bool {
        true
    }
    fn nop_fill(&self, _: &ArchState, len: u64) -> Vec<u8> {
        self.padding
            .iter()
            .copied()
            .cycle()
            .take(len as usize)
            .collect()
    }
    fn default_dialect(&self) -> Dialect {
        if self.mnemonic.is_some() {
            Dialect::EightBit
        } else {
            Dialect::Gas
        }
    }
    fn mnemonics(&self) -> Option<fn(&str) -> bool> {
        self.mnemonic
    }
    fn bit_operands(&self) -> bool {
        self.name == "spc700"
    }
    fn directive(
        &self,
        cx: &mut AsmCtx<'_>,
        name: &str,
        _: &mut crate::cursor::Cursor<'_>,
    ) -> bool {
        if self.name == "spc700" && matches!(name, ".p0" | ".p1") {
            cx.state.private = u64::from(name == ".p1");
            return true;
        }
        false
    }
    fn comments(&self) -> CommentSyntax {
        CommentSyntax {
            anywhere: &[";", "//"],
            line_start: &[],
        }
    }
    fn tune_lexer(&self, cfg: &mut LexConfig) {
        cfg.stmt_sep.clear();
        cfg.number_prefixes.push(('$', 16));
    }
    fn assemble(&self, cx: &mut AsmCtx<'_>, i: &InsnRequest<'_>) -> Encoding {
        let m = cx.name(i.mnemonic).to_ascii_lowercase();
        let variants = (self.encode)(cx, i, &m)?;
        // MACRO-11 reports an unaligned instruction at its final address.
        if self.alignment > 1 && cx.dialect != Dialect::Macro11 {
            let align = u64::from(self.alignment);
            cx.requests.push(super::Request::AlignCode {
                align,
                max_skip: align - 1,
            });
            cx.requests.push(super::Request::RecordAlign(align));
        }
        Some(variants)
    }
}

fn immediate(ts: &[Token]) -> &[Token] {
    match ts {
        [h, rest @ ..] if h.is_punct(Punct::Hash) => rest,
        _ => ts,
    }
}

fn reg_num(name: &str, max: u8) -> Option<u8> {
    let n = name.strip_prefix('r')?;
    if !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok().filter(|&r| r <= max)
}

fn field(v: &mut Variant, offset: u32, expr: ExprRef, kind: FixupKind, span: Span) {
    v.fixups.push(Fixup {
        offset,
        expr,
        kind,
        span,
    });
}

fn append(v: &mut Variant, expr: ExprRef, kind: FixupKind, span: Span) {
    let n = v.bytes.len();
    field(v, n as u32, expr, kind, span);
    v.bytes.resize(n + kind.size as usize, 0);
}
