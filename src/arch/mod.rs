//! Architecture backends.
//!
//! Every CPU architecture implements [`Architecture`]. Backends are compiled
//! in behind cargo features and looked up by name, so a single source file can
//! switch between them with `.arch` and emit, say, x86 and ARM code into
//! different sections of the same object.
//!
//! [`lookup`] and [`available`] are how a caller names one. The backends
//! themselves — their opcode tables, operand parsers, encoders and relocation
//! numbers — are the crate's own and are not API; [`Architecture`] is the
//! seam between the core and one, and only its methods that describe the
//! target are API.

use crate::cursor::Cursor;
use crate::diag::DiagBag;
use crate::expr::{ExprArena, ExprParser, ExprRef};
use crate::intern::{Interner, Name};
use crate::lexer::{LitPool, Token};
use crate::section::{FragKind, SectionId, Variant};
use crate::source::Span;
use crate::symbol::{Binding, SymbolId, SymbolTable, SymbolValue};

// Backend internals — the opcode tables, the operand parsers, the encoders
// and the relocation numbers — are the crate's own, not API anyone depends
// on, so every backend module is crate-visible and only the `lookup` and
// `NAMES` below reach into it.
#[cfg(feature = "aarch64")]
pub(crate) mod aarch64;
#[cfg(feature = "arm")]
pub(crate) mod arm;
#[cfg(any(feature = "aarch64", feature = "arm"))]
pub(crate) mod arm_alias;
#[cfg(feature = "avr")]
pub(crate) mod avr;
#[cfg(feature = "avr")]
pub use avr::AvrFlag;
#[cfg(feature = "retro")]
mod classic;
#[cfg(feature = "retro")]
pub(crate) mod dec_float;
#[cfg(feature = "m68k")]
pub(crate) mod m68k;
#[cfg(feature = "mips")]
pub(crate) mod mips;
#[cfg(feature = "retro")]
pub(crate) mod motorola;
#[cfg(feature = "msp430")]
pub(crate) mod msp430;
#[cfg(feature = "msp430")]
pub use msp430::{
    Isa as Msp430Cpu,
    option::{Msp430Errata, Msp430Flag},
};
#[cfg(feature = "powerpc")]
pub(crate) mod powerpc;
#[cfg(feature = "riscv")]
pub(crate) mod riscv;
#[cfg(feature = "rl78")]
pub(crate) mod rl78;
#[cfg(feature = "rx")]
pub(crate) mod rx;
#[cfg(feature = "rx")]
pub use rx::option::RxFlag;
#[cfg(feature = "sparc")]
pub(crate) mod sparc;
#[cfg(feature = "sparc")]
pub use sparc::SparcMemoryModel;
#[cfg(feature = "superh")]
pub(crate) mod superh;
#[cfg(feature = "v850")]
pub(crate) mod v850;
#[cfg(feature = "x86")]
pub(crate) mod x86;
#[cfg(feature = "x86")]
pub use x86::option::{X86Flag, X86Optimization};

// Not API. These two are reached from the integration tests, which are their
// own crates, so `pub(crate)` is not enough for them; they are no more part
// of the supported surface than the backends above.
#[cfg(feature = "k78")]
#[doc(hidden)]
pub mod k78;
#[cfg(feature = "retro")]
#[doc(hidden)]
pub mod retro;

/// A small, per-backend cache for the static part of instruction selection.
/// The spelling check covers both slot collisions and the case where a
/// backend is reused with another assembler's interner. CPU features, operand
/// types, aliases and any other mutable state must be checked on every use.
#[cfg(any(feature = "aarch64", feature = "x86"))]
struct Mnemonics<T>(std::cell::RefCell<Vec<MnemonicSlot<T>>>);
#[cfg(any(feature = "aarch64", feature = "x86"))]
type MnemonicSlot<T> = Option<std::sync::Arc<Mnemonic<T>>>;

#[cfg(any(feature = "aarch64", feature = "x86"))]
struct Mnemonic<T> {
    text: String,
    info: T,
}

#[cfg(any(feature = "aarch64", feature = "x86"))]
impl<T> Default for Mnemonics<T> {
    fn default() -> Self {
        Self(Default::default())
    }
}

#[cfg(any(feature = "aarch64", feature = "x86"))]
impl<T> Mnemonics<T> {
    fn get(
        &self,
        id: Name,
        text: &str,
        decode: impl FnOnce(&str) -> T,
    ) -> std::sync::Arc<Mnemonic<T>> {
        let mut slots = self.0.borrow_mut();
        if slots.is_empty() {
            slots.resize_with(128, || None);
        }
        let slot = &mut slots[id.index() % 128];
        if let Some(found) = slot
            && (found.text == text || found.text.eq_ignore_ascii_case(text))
        {
            return std::sync::Arc::clone(found);
        }
        let text = text.to_ascii_lowercase();
        let info = decode(&text);
        let entry = std::sync::Arc::new(Mnemonic { text, info });
        *slot = Some(std::sync::Arc::clone(&entry));
        entry
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Endian {
    Little,
    Big,
}

impl Endian {
    pub fn write(self, out: &mut [u8], value: u64) {
        let n = out.len();
        for (i, slot) in out.iter_mut().enumerate() {
            let shift = match self {
                Endian::Little => i,
                Endian::Big => n - 1 - i,
            };
            *slot = (value >> (shift * 8)) as u8;
        }
    }

    /// Reads up to eight bytes back as an integer in this byte order.
    pub fn read(self, src: &[u8]) -> u64 {
        let n = src.len();
        let mut v = 0u64;
        for (i, b) in src.iter().enumerate() {
            let shift = match self {
                Endian::Little => i,
                Endian::Big => n - 1 - i,
            };
            v |= (*b as u64) << (shift * 8);
        }
        v
    }

    pub fn bytes(self, value: u64, n: usize) -> Vec<u8> {
        let mut v = vec![0u8; n];
        self.write(&mut v, value);
        v
    }
}

/// A bit of [`ArchState::features`] set by NASM's `default rel`: a memory
/// operand with no register in it is RIP-relative. Only x86 reads it.
#[doc(hidden)]
pub const FEATURE_DEFAULT_REL: u64 = 1 << 63;

/// One of the three target-selecting options GNU as spells `-march=`,
/// `-mcpu=` and `-mfpu=`; see [`Architecture::select_option`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum CpuOption {
    /// An architecture: `-march=armv7-a`, with `+`-separated extensions
    /// after it.
    Arch,
    /// A CPU, which on both ARM and AArch64 wins over an architecture given
    /// as well: `-mcpu=cortex-a53`, extensions likewise.
    Cpu,
    /// A floating-point and SIMD unit: `-mfpu=neon-vfpv4`.
    Fpu,
}

impl CpuOption {
    /// How the option is written, for a diagnostic.
    pub fn flag(self) -> &'static str {
        match self {
            CpuOption::Arch => "-march=",
            CpuOption::Cpu => "-mcpu=",
            CpuOption::Fpu => "-mfpu=",
        }
    }
}

/// An ELF expression evaluated by the linker on a stack. The core
/// pushes the reference's symbol plus addend followed by the optional
/// subtrahend, then emits the operations at the same offset.
#[derive(Debug)]
#[doc(hidden)]
pub struct StackRelocs {
    /// Relocation that pushes a symbol plus addend.
    pub symbol: u32,
    /// Ordered (type, addend) pairs against symbol zero, including the
    /// subtraction for a difference and the final field write.
    pub operations: Vec<(u32, i64)>,
}

/// Initial target settings that source directives can change locally.
///
/// Not `Copy`, and neither are the per-architecture flags it carries: a
/// later option may have to hold a string.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum TargetFlag {
    /// Emit x86 GOT relocations that permit linker relaxation.
    #[cfg(feature = "x86")]
    X86RelaxRelocations(bool),
    /// x86 syntax and instruction encoding settings.
    #[cfg(feature = "x86")]
    X86(X86Flag),
    /// Allow linker relaxation on RISC-V.
    Relax(bool),
    /// Select position-independent addressing for RISC-V, MIPS or SPARC.
    Pic(bool),
    /// Microchip AVR assembler options.
    #[cfg(feature = "avr")]
    Avr(AvrFlag),
    /// MSP430 memory model and device options.
    #[cfg(feature = "msp430")]
    Msp430(Msp430Flag),
    /// Renesas RX position-independent data options.
    #[cfg(feature = "rx")]
    Rx(RxFlag),
    /// Memory ordering required by a SPARC V9 object.
    #[cfg(feature = "sparc")]
    SparcMemoryModel(SparcMemoryModel),
    /// Warn about RISC-V CSR availability and writes to read-only CSRs.
    CsrCheck(bool),
}

impl TargetFlag {
    /// Canonical command-line spelling.
    pub fn flag(&self) -> &'static str {
        match self {
            #[cfg(feature = "x86")]
            Self::X86(flag) => flag.flag(),
            #[cfg(feature = "x86")]
            Self::X86RelaxRelocations(true) => "-mrelax-relocations=yes",
            #[cfg(feature = "x86")]
            Self::X86RelaxRelocations(false) => "-mrelax-relocations=no",
            Self::Relax(true) => "-mrelax",
            Self::Relax(false) => "-mno-relax",
            Self::Pic(true) => "-fpic",
            Self::Pic(false) => "-fno-pic",
            #[cfg(feature = "avr")]
            Self::Avr(flag) => flag.flag(),
            #[cfg(feature = "msp430")]
            Self::Msp430(flag) => flag.flag(),
            #[cfg(feature = "rx")]
            Self::Rx(flag) => flag.flag(),
            #[cfg(feature = "sparc")]
            Self::SparcMemoryModel(model) => model.flag(),
            Self::CsrCheck(true) => "-mcsr-check",
            Self::CsrCheck(false) => "-mno-csr-check",
        }
    }
}

/// Operand syntax flavour. Distinct from the [`crate::lexer::Dialect`]: GAS can
/// assemble Intel-syntax operands via `.intel_syntax`, keeping `#` comments.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Syntax {
    /// `mov %rbx, %rax` — source first, sigils on registers and immediates.
    Att,
    /// `mov rax, rbx` — destination first.
    Intel,
}

/// Which strings start a comment, for GNU-style source.
///
/// This is a per-target choice in GNU as, not a dialect-wide one, because the
/// characters it would otherwise use are taken: ARM, AArch64 and SPARC all
/// write immediates as `#1`, so on those targets `#` can only be a comment at
/// the start of a line.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct CommentSyntax {
    /// Start a comment anywhere on a line.
    pub anywhere: &'static [&'static str],
    /// Start a comment only in the first column (after leading whitespace).
    pub line_start: &'static [&'static str],
}

impl CommentSyntax {
    /// `#` and `//` everywhere: x86, RISC-V, MIPS and PowerPC.
    pub const HASH: CommentSyntax = CommentSyntax {
        anywhere: &["#", "//"],
        line_start: &[],
    };
}

/// What a relocation modifier makes of a value in a flat binary; see
/// [`Architecture::flat_modifier`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum FlatModifier {
    /// The value itself. `call foo@PLT` in an image with no PLT calls `foo`.
    Plain,
    /// The value relative to the field, even in a field that is otherwise
    /// absolute: x86-64's `R_X86_64_PLT32` is `L + A - P`, so `.long foo@PLT`
    /// in a static image is the distance to `foo`.
    PcRelative,
    /// Something only a linker creates, such as a GOT entry; refused.
    LinkerOnly,
    /// Part of the value, taken as it is written into the field: AVR's
    /// `lo8(x)` is the low byte of `x`, and `pm(x)` is `x` counted in words,
    /// which `x` has to be a multiple of `unit` for. Such a modifier is
    /// arithmetic rather than something only a linker can do, so it applies
    /// wherever the value is known, in an object as well as in a flat image.
    /// `write` is the field's [`FieldEncoding::Scatter`] function.
    ///
    /// [`FieldEncoding::Scatter`]: crate::section::FieldEncoding::Scatter
    #[non_exhaustive]
    Field {
        write: fn(u64, i64) -> u64,
        unit: u8,
    },
}

/// What a relocation modifier means for an instruction's fixup; see
/// [`Architecture::fixup_modifier_reloc`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum FixupModifier {
    /// The relocation the modifier selects.
    Reloc(u32),
    /// The backend read the modifier as it encoded the instruction, so the
    /// fixup already carries the relocation it chose: PowerPC picks one from
    /// the whole chain of modifiers and the shape of the field, and SPARC's
    /// thread-local operators are operand syntax of their own.
    Encoded,
    /// Not a modifier this backend has a relocation for on this field, which
    /// is refused rather than relocated as if the modifier were not there.
    Unknown,
}

/// A relocation modifier spelled the way this target's GNU as writes it, for
/// a diagnostic that names it back: `lo8()` on AVR, `%dtprel()` on AArch64,
/// `(GOT)` on ARM, and `x@got` everywhere else. The directive a
/// [`Architecture::percent_modifiers`] spelling belongs to is one that reads
/// them all, since the name is what is being described rather than the field.
pub(crate) fn written_modifier(arch: &dyn Architecture, name: &str) -> String {
    if arch.expr_modifiers().contains(&name) {
        format!("`{name}()`")
    } else if arch.percent_modifiers(".xword").contains(&name) {
        format!("`%{}()`", name.trim_start_matches('%'))
    } else if arch.data_paren_modifiers().contains(&name) {
        format!("`({name})`")
    } else {
        format!("`@{name}`")
    }
}

/// Something a backend asks the core to do to the section, which it cannot do
/// itself because sections belong to the core. Queued on
/// [`AsmCtx::requests`] and carried out once the statement is assembled.
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum Request {
    /// Check an 8051 operand once forward address declarations are known.
    #[cfg(feature = "retro")]
    CheckMcs51Address(ExprRef, retro::mcs51::AddressSpace),
    /// Validate an AArch64 prefix against the instruction at PC+4 once
    /// alignment and layout are known.
    #[cfg(feature = "aarch64")]
    CheckMovprfx,
    /// Pads to a multiple of `align` bytes with zeros, even in code: GNU as's
    /// `frag_align (n, 0, 0)`, which ARM's `.arm` and literal pools use.
    AlignZero(u64),
    /// Raises the section's alignment to at least this many bytes, without
    /// padding anything: GNU as's `record_alignment`.
    RecordAlign(u64),
    /// Mention a symbol without emitting a relocation, as MSP430 `.refsym`
    /// requests for an archive member the linker should pull in.
    Reference(Name),
    /// Mark an instruction set that needs a section attribute in ELF.
    ElfProcessorFlags(u64),
    /// Save or restore the selected processor within the active backend.
    /// PowerPC uses `.machine push/pop`, MIPS uses `.set push/pop`.
    PushCpu(usize),
    PopCpu,
    /// Pads with no-ops to a multiple of `align` bytes, but only where that
    /// takes at most `max_skip`, as `.p2align` with a maximum does. Unlike
    /// the other requests, this one is carried out *before* the instruction
    /// that asked for it is emitted, so the padding goes in front of it and a
    /// label on the line before stays on the padding: both references do that
    /// to keep a POWER10 prefixed instruction from straddling a 64-byte
    /// boundary.
    #[non_exhaustive]
    AlignCode {
        align: u64,
        max_skip: u64,
    },
    /// A value the instruction loads from the section's literal pool; see
    /// [`AsmCtx::literal`].
    Literal(LiteralRequest),
    /// Writes out the section's literal pool here: `.ltorg`.
    FlushLiterals,
    /// Fill the saved AVR interrupt handler's entry and exit fragments.
    #[cfg(feature = "avr")]
    AvrIsr(avr::isr::Expansion),
    /// Append a five-word GNU profile record to the MSP430 `.profiler` section.
    #[cfg(feature = "msp430")]
    #[non_exhaustive]
    Msp430Profile {
        flags: u16,
        fields: [Option<ExprRef>; 3],
    },
    /// An ARM EHABI unwind annotation for the current function.
    #[cfg(feature = "arm")]
    ArmUnwind(arm::ehabi::Directive),
    /// Bytes a directive stands for, with the fixups into them, which the
    /// backend built itself. MIPS's `.cpload` and its relatives are each a
    /// short instruction sequence that sets `$gp` up, and its `.gpword` and
    /// thread-local data directives are a word carrying a relocation no
    /// generic data directive can spell. `code` says the bytes are
    /// instructions, so that the section counts as holding some.
    #[non_exhaustive]
    Emit {
        bytes: Variant,
        code: bool,
    },
    /// Code padding whose byte count may depend on forward labels.
    #[cfg(feature = "x86")]
    X86Nops(x86::nops::Nops),
    /// A relocation that covers no bytes, placed where the section stands,
    /// so on whatever is emitted next: AArch64's `.tlsdesccall sym` marks the
    /// `blr` after it for the linker that rewrites the sequence, and ARM's
    /// `.tlsdescseq sym` the next instruction of a descriptor sequence. The
    /// fixup's kind is zero bytes wide.
    ///
    /// ARM's GNU as treats its directive as data for the mapping symbols,
    /// which the instruction after it then marks again as code: `as_data`
    /// says so. It also gives the relocation a field of `within` bytes that
    /// has to lie inside one of its fragments, so that many bytes must follow
    /// before anything that starts another — an alignment, a `.space`, the
    /// end of a relaxable instruction, or the end of the section. Zero asks
    /// for nothing more than something after the mark.
    #[non_exhaustive]
    Mark {
        expr: ExprRef,
        kind: crate::section::FixupKind,
        as_data: bool,
        within: u8,
    },
    /// What an attribute directive — ARM's `.eabi_attribute`, RISC-V's
    /// `.attribute`, PowerPC's `.gnu_attribute` — said one tag of the
    /// object's build attributes is. It replaces whatever
    /// [`Architecture::elf_attributes`] gave that tag of the section whose
    /// [`AttrBody::Tags`] names this vendor, and is added in tag order if
    /// the backend left it out.
    #[non_exhaustive]
    Attribute {
        vendor: &'static str,
        tag: u32,
        value: AttrValue,
    },
    /// The bytes this statement emits start with an `it` instruction the
    /// backend made up for a conditional Thumb instruction that had no block
    /// of its own; see [`crate::assembler::ImplicitIt`]. The core remembers
    /// which fragment they went into, because the `it`'s mask says how many
    /// instructions the block covers and every instruction that joins it has
    /// to write the halfword again.
    ImplicitIt,
    /// Writes the halfword of the `it` the last [`Request::ImplicitIt`]
    /// marked, which another instruction joining its block has widened. It
    /// goes into every variant of that fragment, since layout has yet to
    /// pick one, and is dropped where the fragment is not in this section:
    /// GNU as keeps its `it` state per section, so the block does not
    /// outlive one.
    ImplicitItMask([u8; 2]),
}

/// One value in an ELF build-attributes section.
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum AttrValue {
    /// Written as a ULEB128.
    Int(u64),
    /// Written as a NUL-terminated string.
    Str(String),
}

/// What one of [`Architecture::elf_attributes`]'s sections holds.
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum AttrBody {
    /// Bytes, written as they are: MIPS's `.reginfo` and V850's
    /// `.note.renesas` are structures, not attributes.
    Bytes(Vec<u8>),
    /// An ELF build-attributes section: one vendor section per vendor whose
    /// tags the object carries. The core encodes it, so that an attribute
    /// directive can change a tag first, or add a vendor: GNU as puts what
    /// `.gnu_attribute` says in `.ARM.attributes` and `.riscv.attributes`
    /// next to the processor's, where a target with no such section of its
    /// own gets a `.gnu.attributes` instead.
    Tags(Vec<AttrVendor>),
}

/// One vendor's tags in a build-attributes section.
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct AttrVendor {
    pub name: &'static str,
    /// The `File` subsection's tags, in increasing tag order.
    pub tags: Vec<(u32, AttrValue)>,
}

/// A section the target's reference assembler writes into every object of
/// its own accord; see [`Architecture::elf_attributes`].
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct AttrSection {
    pub name: &'static str,
    /// `sh_type`, which is the target's own: `SHT_LOPROC + 3` for the
    /// processor attributes, `SHT_GNU_ATTRIBUTES` for `.gnu.attributes`, and
    /// `SHT_MIPS_REGINFO` and its relatives for MIPS.
    pub sh_type: u32,
    /// `sh_flags`, raw: `.reginfo` is allocated, and `.MIPS.options` also
    /// carries `SHF_MIPS_NOSTRIP`, which the section model has no name for.
    pub sh_flags: u64,
    pub align: u64,
    pub entsize: u64,
    pub body: AttrBody,
}

/// `SHT_LOPROC + 3`: the processor build attributes, which is what ARM,
/// RISC-V and MSP430 call their own section.
#[doc(hidden)]
pub const SHT_ATTRIBUTES: u32 = 0x7000_0003;
/// `SHT_GNU_ATTRIBUTES`, the vendor-neutral `.gnu.attributes`.
#[doc(hidden)]
pub const SHT_GNU_ATTRIBUTES: u32 = 0x6fff_fff5;

impl AttrSection {
    /// A build-attributes section with the processor attributes type, no
    /// flags and no alignment, which is how every such section is written.
    pub fn attributes(
        name: &'static str,
        vendor: &'static str,
        tags: Vec<(u32, AttrValue)>,
    ) -> AttrSection {
        AttrSection {
            name,
            sh_type: if name == ".gnu.attributes" {
                SHT_GNU_ATTRIBUTES
            } else {
                SHT_ATTRIBUTES
            },
            sh_flags: 0,
            align: 1,
            entsize: 0,
            body: AttrBody::Tags(vec![AttrVendor { name: vendor, tags }]),
        }
    }
}

/// An ELF build-attributes section: `'A'`, then a vendor section each,
/// holding a `File` subsection of `tag, value` pairs.
///
/// Both lengths count themselves and are written in the object's byte order,
/// so a big-endian PowerPC object's are not a little-endian ARM one's. The
/// order is the order of `tags`; GNU as and llvm-mc write them by increasing
/// tag number.
pub(crate) fn encode_attributes(vendors: &[AttrVendor], endian: Endian) -> Vec<u8> {
    let word = |v: u32| match endian {
        Endian::Little => v.to_le_bytes(),
        Endian::Big => v.to_be_bytes(),
    };
    let mut out = vec![b'A'];
    for vendor in vendors {
        let mut body = Vec::new();
        for (tag, value) in &vendor.tags {
            write_uleb(&mut body, u64::from(*tag));
            match value {
                AttrValue::Int(v) => write_uleb(&mut body, *v),
                AttrValue::Str(s) => {
                    body.extend_from_slice(s.as_bytes());
                    body.push(0);
                }
            }
        }
        // The `File` subsection: its tag, its length, and the pairs.
        let mut sub = vec![1u8];
        sub.extend_from_slice(&word(5 + body.len() as u32));
        sub.extend_from_slice(&body);
        out.extend_from_slice(&word(4 + vendor.name.len() as u32 + 1 + sub.len() as u32));
        out.extend_from_slice(vendor.name.as_bytes());
        out.push(0);
        out.extend_from_slice(&sub);
    }
    out
}

fn write_uleb(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// One use of a literal pool entry.
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct LiteralRequest {
    /// The label the instruction refers to, defined where the entry lands.
    pub label: Name,
    pub value: Literal,
    /// Entry width in bytes.
    pub size: u8,
    /// Whether the number was written without a negation, which is GNU as's
    /// `X_unsigned` and part of what makes two of its ARM pool entries the
    /// same: `-1` and `0xffffffffffffffff` are one `i64` and two entries,
    /// and so are `4` and `8-4`. An entry that is not a number, and a pool
    /// whose backend groups its entries by width, has no use for it.
    pub unsigned: bool,
    pub span: Span,
}

/// A literal pool entry's value.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum Literal {
    /// A number, as it was when the instruction was read.
    Const(i64),
    /// Anything else, which the entry relocates if it has to.
    Expr(ExprRef),
}

/// How a backend's literal pool is laid out; see
/// [`Architecture::literal_pool`] and the crate's `literals` module. The two
/// references differ, so each backend says which it follows.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum LiteralPool {
    /// A pool per entry width, written narrowest first, each run aligned to
    /// its own width: GNU as's AArch64 (`add_to_lit_pool` there keeps a
    /// `literal_pool` per size and `s_ltorg` walks them in order).
    ByWidth,
    /// One array of four-byte slots, filled in the order the literals were
    /// asked for: GNU as's ARM. An eight-byte entry takes two slots and has
    /// to start at an eight-aligned one, so a padding slot may go in front
    /// of it — and a later four-byte entry fills that padding slot rather
    /// than appending.
    Slots,
}

/// A PC-relative reference to a symbol defined in the fixup's own section,
/// as [`Architecture::defers_to_linker`] is asked about it.
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct SameSectionRef<'a> {
    /// Target settings for the referencing fragment.
    pub state: &'a ArchState,
    /// The symbol's ELF visibility controls shared-object interposition.
    pub visibility: crate::symbol::Visibility,
    /// Target-specific properties such as the ELFv2 local entry offset.
    pub target_flags: u8,
    /// The binding of the symbol as written: `alias` in `call alias` after
    /// `.set alias, target`, not `target`.
    pub binding: Binding,
    /// The relocation the reference would get, after any `@` modifier.
    pub reloc: u32,
    /// The `@` modifier, lowercased, if the reference was written with one.
    pub modifier: Option<&'a str>,
    /// Whether the instruction has more than one size to relax between.
    pub relaxable: bool,
}

/// How relaxation picks instruction sizes, as each reference assembler does;
/// see [`Architecture::relaxation`]. Where a file uses backends that relax
/// differently, the one listed last here wins for the whole file, since each
/// is a refinement of the ones before it.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum Relaxation {
    /// Every size is chosen at once from the previous pass's addresses, and
    /// only grows. Layout starts each instruction at its smallest candidate,
    /// which finds the smallest layout whenever a form that reaches a target
    /// also reaches every nearer one.
    FromLastPass,
    /// Sizes are chosen walking each section in order, as GNU as's generic
    /// `relax_frag` chooses them, and only grow. The two can settle on
    /// different layouts: a branch that was out of reach at the previous
    /// pass's addresses, and is back in reach once an alignment has absorbed
    /// an earlier branch's growth, stays short when sized in order and grows
    /// when not. SuperH's GNU as works this way.
    InOrder,
    /// Sizes are picked afresh on every pass, walking each section in order,
    /// the way GNU as's ARM port picks them (`arm_relax_frag`). A target in a
    /// fragment the walk has yet to reach is taken to have moved by the
    /// growth so far, less what each alignment in between would absorb of it
    /// (GNU's `relaxed_symbol_addr`), which can let a fragment shrink back. A
    /// fragment that takes a larger candidate on a pass where nothing before
    /// it grew keeps that size for good, which is how GNU as stops the walk
    /// from cycling.
    EachPass,
    /// Every size is re-picked on each pass, and may shrink, with a target
    /// ahead moved by the growth so far as decided by its last-pass address.
    /// RX needs it: `bra.s` reaches 3 to 10 bytes forward, not 0 to 10, so a
    /// branch that was too close early on can come within reach once the code
    /// around it grows. GNU as's RX port re-picks every size for this reason,
    /// under a limit on how often one fragment may flip.
    Shrinking,
}

/// How a target resolves a bare word before the dialect's directive table.
/// Not API.
#[doc(hidden)]
#[derive(Copy, Clone)]
pub enum BareWord {
    /// Keep a mnemonic that would otherwise collide with a directive.
    Instruction,
    /// A dotted directive such as `.space`.
    Directive(&'static str),
    /// A data directive accepting strings and expressions of a given width.
    Data(u8),
    /// A symbol declaration promising an address on the direct page.
    Direct,
}

/// Mutable, architecture-specific assembler state.
///
/// Kept outside the [`Architecture`] object so backends stay `&self` and can be
/// shared, while `.code64`, `.arch` extensions and similar directives still
/// have somewhere to record what they changed.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ArchState {
    /// Operating mode width in bits (x86: 16, 32 or 64).
    #[doc(hidden)]
    pub bits: u8,
    #[doc(hidden)]
    pub syntax: Syntax,
    /// Bitset of optional instruction-set extensions the backend defines.
    #[doc(hidden)]
    pub features: u64,
    /// Which instructions the target selected has, as a bitset in the
    /// backend's own numbering: what `.arch`, `.cpu`, `.fpu` and
    /// `.arch_extension`, or `-march=`, `-mcpu=` and `-mfpu=`, settled on.
    /// Three words because that is what the two backends that gate on it
    /// need: GNU as's ARM feature set is four 32-bit words, and its AArch64
    /// one is 148 bits. Zero for a backend that assembles the same
    /// instructions whatever the source declares.
    #[doc(hidden)]
    pub cpu_features: [u64; 3],
    /// Set by `.intel_syntax noprefix` / `prefix`.
    #[doc(hidden)]
    pub intel_register_prefix: bool,
    /// Bitset of what the source has used so far, in the backend's own terms,
    /// for header fields that describe the object's contents rather than the
    /// options it was assembled with: GNU as for SuperH derives `e_flags` from
    /// the least capable CPU that has every instruction in the file.
    #[doc(hidden)]
    pub used: u64,
    /// What one statement leaves for the next in the backend's own terms:
    /// ARM's open `it` block, and a `.thumb_func` waiting for its label.
    #[doc(hidden)]
    pub private: u64,
}

/// What a PC-relative reference's target is, for
/// [`Architecture::interwork`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct InterworkTarget {
    /// The bits [`Architecture::label_flags`] gave the target's label.
    pub flags: u8,
    pub ty: crate::symbol::SymType,
    /// Defined in the section the reference is in.
    pub same_section: bool,
    /// Global or weak, or not defined here at all: another definition may
    /// take its place at link time.
    pub global: bool,
    /// Declared weak, whatever its visibility. GNU as resolves a PC-relative
    /// ARM load against a global symbol in the same section and refuses one
    /// against a weak symbol, which [`InterworkTarget::preemptible`] cannot
    /// tell apart.
    pub weak: bool,
    /// Global with default visibility, weak, or undefined: another object's
    /// definition can take its place even within one link.
    pub preemptible: bool,
    /// Whether the output is an object, with a linker still to come.
    pub relocatable: bool,
}

/// What a branch becomes once its target is known; see
/// [`Architecture::interwork`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum Interwork {
    /// Resolved, or relocated, as written.
    AsWritten,
    /// Left to the linker, however near the target is.
    Relocate,
    /// Something only a linker builds, described for the diagnostic.
    LinkerOnly(&'static str),
    /// Another instruction: the word, read in the target's byte order, put
    /// through `patch`, and the field written as `kind` describes.
    #[non_exhaustive]
    Becomes {
        patch: fn(u64) -> u64,
        kind: crate::section::FixupKind,
    },
}

/// One instruction to assemble, as the generic parser saw it.
#[non_exhaustive]
#[doc(hidden)]
pub struct InsnRequest<'t> {
    pub mnemonic: Name,
    pub mnemonic_span: Span,
    /// Every token after the mnemonic, up to the end of the statement. The
    /// backend splits these itself, since operand grammar is arch-specific
    /// (x86 memory operands, ARM register lists, and so on).
    pub operands: &'t [Token],
    /// Span of the whole statement.
    pub span: Span,
}

impl InsnRequest<'_> {
    pub fn cursor(&self) -> Cursor<'_> {
        Cursor::new(self.operands)
    }
}

/// The slice of assembler state a backend may touch.
#[non_exhaustive]
#[doc(hidden)]
pub struct AsmCtx<'a> {
    #[cfg(any(feature = "aarch64", feature = "arm"))]
    pub(crate) arm_aliases: Option<&'a arm_alias::Aliases>,
    pub interner: &'a mut Interner,
    pub exprs: &'a mut ExprArena,
    pub diags: &'a mut DiagBag,
    pub pool: &'a LitPool,
    /// Read-only: backends resolve named constants, never define them.
    pub symbols: &'a SymbolTable,
    pub state: &'a mut ArchState,
    /// The source dialect, which decides operand spelling as much as lexing:
    /// the same m68k register is `%d0` to GNU as and `d0` in Motorola source.
    pub dialect: crate::lexer::Dialect,
    /// The object format being written, for
    /// [`AsmCtx::fixed_label_distance`]. Not API.
    #[doc(hidden)]
    pub format: crate::output::Format,
    /// [`Architecture::bit_addressing`] for the active backend, which decides
    /// whether `P1.3` in an expression is a bit address.
    pub bit_dot: bool,
    /// Whether to read Intel 8080/8085 word operators in this source.
    pub(crate) intel_words: bool,
    /// [`Architecture::uppercase_modifiers`] for the active backend, which
    /// decides whether `x@tlsgd` names a relocation modifier at all.
    pub upper_modifiers: bool,
    /// When a conditional Thumb instruction with no `it` block of its own
    /// gets one made up for it, which only the ARM backend reads.
    pub implicit_it: crate::assembler::ImplicitIt,
    /// Whether the `it` a [`Request::ImplicitIt`] made up is in this section,
    /// and so still a block this section's next instruction may join.
    pub implicit_it_here: bool,
    /// Read-only: what has been emitted so far, for
    /// [`AsmCtx::fixed_distance`].
    pub sections: &'a [crate::section::Section],
    /// The section the statement is assembled into.
    pub section: crate::section::SectionId,
    /// In `.struct` and `.offset`, operand widths can depend on the
    /// current absolute value of `.`.
    pub(crate) absolute_offset: Option<u64>,
    /// Set by a backend whose reference assembler would give this instruction
    /// a fragment that relaxation revisits, though it has one encoding here;
    /// see [`crate::section::Fragment::relaxable`].
    pub relaxable: bool,
    /// What the statement needs done to the section beyond its own bytes;
    /// see [`Request`].
    pub requests: Vec<Request>,
    /// Read-only: the source text, for an operand no token can carry, such as
    /// an m68k floating-point immediate (`#1.5`), which lexes as `1`, `.`,
    /// `5`.
    pub sources: &'a crate::source::SourceMap,
}

impl AsmCtx<'_> {
    /// Fixed-width A32 and A64 instructions use the same .inst syntax
    /// and little-endian instruction byte order. Thumb also needs to
    /// recognize narrow instructions and advance IT and VPT state.
    #[cfg(any(feature = "aarch64", feature = "arm"))]
    fn arm_inst_words(&mut self, cur: &mut Cursor<'_>) {
        if cur.at_end() {
            return;
        }
        let mut bytes = Vec::new();
        loop {
            let span = cur.peek().span;
            let Some(expr) = self.expr_parser().parse(cur) else {
                return;
            };
            let Some(value) = self.constant(expr) else {
                self.error(span, ".inst requires a constant expression");
                return;
            };
            if !(-0x1_0000_0000..=0xffff_ffff).contains(&value) {
                self.diags
                    .warning(span, ".inst truncates the instruction to 32 bits");
            }
            bytes.extend_from_slice(&(value as u32).to_le_bytes());
            if cur.eat_punct(crate::lexer::Punct::Comma).is_none() {
                break;
            }
        }
        self.requests.push(Request::Emit {
            bytes: Variant::new(bytes),
            code: true,
        });
    }

    /// Places `value` in the current section's literal pool and returns an
    /// expression for the address of its entry.
    ///
    /// The pool is written out at the next `.ltorg`, or at the end of the
    /// section, and equal entries are shared the way GNU as shares them: the
    /// same number, or the same symbol plus the same addend. Until then the
    /// entry's address is a label with a name no source can spell.
    pub fn literal(&mut self, value: Literal, size: u8, span: Span) -> ExprRef {
        self.literal_from(value, size, span, true)
    }

    /// The same, saying as well whether the number was written without a
    /// negation; see [`LiteralRequest::unsigned`].
    pub(crate) fn literal_from(
        &mut self,
        value: Literal,
        size: u8,
        span: Span,
        unsigned: bool,
    ) -> ExprRef {
        // The arena only grows, and grows below, so its length names each
        // entry once.
        let n = self.exprs.len();
        let label = self.interner.intern(&format!(".L\u{0}lit.{n}"));
        self.requests.push(Request::Literal(LiteralRequest {
            label,
            value,
            size,
            unsigned,
            span,
        }));
        self.exprs.alloc(crate::expr::ExprKind::Sym(label), span)
    }

    pub fn expr_parser(&mut self) -> ExprParser<'_> {
        ExprParser {
            absolute: self.absolute_offset.map(|offset| (offset, self.symbols)),
            arena: self.exprs,
            interner: self.interner,
            diags: self.diags,
            // `$` is an immediate marker in AT&T, not the location counter.
            dollar_is_here: self.dialect.dollar_is_here(),
            // The x86 operand parser handles brackets as memory references.
            bracket_groups: false,
            star_is_here: self.dialect.star_is_here(),
            dialect: self.dialect,
            bit_dot: self.bit_dot,
            intel_words: self.intel_words,
            strings: Some(self.pool),
            omf: self.format == crate::output::Format::Omf,
            paren_modifiers: &[],
            upper_modifiers: self.upper_modifiers,
        }
    }

    pub fn name(&self, n: Name) -> &str {
        self.interner.get(n)
    }

    /// The first relocation modifier (`foo wrt ..got`, `foo@PLT`) in an
    /// expression, if any.
    pub fn find_modifier_for(&self, e: crate::expr::ExprRef) -> Option<Name> {
        use crate::expr::ExprKind::*;
        match &self.exprs.get(e).kind {
            Modifier(n, _) => Some(*n),
            Unary(_, a) => self.find_modifier_for(*a),
            Binary(_, a, b) => self
                .find_modifier_for(*a)
                .or_else(|| self.find_modifier_for(*b)),
            _ => None,
        }
    }

    /// The constant value of an expression, following `.set` definitions.
    ///
    /// Backends use this to choose an encoding width, so `.set n, 1` followed
    /// by `add $n, %rax` gets the same short form as `add $1, %rax`.
    pub fn constant(&self, e: crate::expr::ExprRef) -> Option<i64> {
        if self.format == crate::output::Format::Omf && self.find_modifier_for(e).is_some() {
            return None;
        }
        crate::expr::SymbolEnv::new(self.exprs, self.symbols).constant(e)
    }

    pub fn error(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.error(span, msg);
    }

    /// The address `e` has now, in a flat image: a constant, or a label whose
    /// section starts at an address the source gave it (the 8-bit dialect's
    /// `ORG`) with nothing between that start and the label that could change
    /// size.
    ///
    /// ca65 reads a label after `.org` as the number it is, so it can choose
    /// zero-page addressing for one defined earlier, just as it does for a
    /// constant; this is what lets the 6502 backend do the same.
    pub fn address_now(&self, e: crate::expr::ExprRef) -> Option<i64> {
        let v = crate::expr::SymbolEnv::new(self.exprs, self.symbols).value(e)?;
        let at = |id: SymbolId| -> Option<i64> {
            let (section, frag) = self.label_position(id)?;
            let origin = self.sections[section.0 as usize].origin?;
            let d = self.fixed_distance((section, 0), (section, frag))?;
            Some(origin as i64 + d)
        };
        let plus = match v.plus {
            Some(p) => at(p)?,
            None => 0,
        };
        let minus = match v.minus {
            Some(m) => at(m)?,
            None => 0,
        };
        Some(v.addend + plus - minus)
    }

    /// Where a label was defined: its section, and the index of the fragment
    /// it starts.
    pub fn label_position(&self, id: SymbolId) -> Option<(SectionId, u32)> {
        match self.symbols.get(id).value {
            SymbolValue::Label { section, frag } => Some((section, frag)),
            _ => None,
        }
    }

    /// Where the statement being assembled starts, in the terms of
    /// [`AsmCtx::label_position`]; this is where its `.` is.
    pub fn here(&self) -> (SectionId, u32) {
        let s = &self.sections[self.section.0 as usize];
        (self.section, s.next_frag_index())
    }

    /// The distance from `from` to `to`, if nothing emitted between them can
    /// change size.
    ///
    /// This is when GNU as's expression parser folds a difference of labels
    /// to a constant as it reads it (`frag_offset_fixed_p`), which decides
    /// the encoding on targets whose backend chooses one by whether an operand
    /// is constant. An alignment, a `.org`, a `.space` or LEB128 value that is
    /// not a constant, or an instruction relaxation may resize between the
    /// two breaks it, even where layout later finds nothing to change.
    pub fn fixed_distance(&self, from: (SectionId, u32), to: (SectionId, u32)) -> Option<i64> {
        fixed_distance(self.sections, self.exprs, self.symbols, from, to)
    }

    /// [`AsmCtx::fixed_distance`] between two labels, for a value the object
    /// may still have to leave to the linker: in a Mach-O object the two also
    /// have to be in one atom, since the linker may move atoms apart, and
    /// llvm-mc leaves a difference that spans two to it. Positions carry the
    /// order the label was defined in ([`crate::symbol::Symbol::def_order`]),
    /// or `u32::MAX` for `.`, since of several labels at one place only those
    /// after a linker-visible one are in its atom.
    #[doc(hidden)]
    pub fn fixed_label_distance(
        &self,
        from: (SectionId, u32, u32),
        to: (SectionId, u32, u32),
    ) -> Option<i64> {
        if self.format == crate::output::Format::MachO
            && crate::output::macho::atom_starts_between(self.interner, self.symbols, from, to)
        {
            return None;
        }
        self.fixed_distance((from.0, from.1), (to.0, to.1))
    }
}

/// Replaces each difference of two labels in `e` with the distance between
/// them, where nothing emitted in between can change size.
///
/// GNU as folds such a difference as it reads the expression, so
/// `addl $_GLOBAL_OFFSET_TABLE_+(.-1b), %ebx` is a relocation against the
/// GOT with a constant addend, and `movl $(2f-1f), %eax` a constant that can
/// choose a short immediate. The expression evaluator has room for only one
/// symbol on either side of a sum, so without this the first would be an
/// error. AArch64 folds a PC-relative target the same way, which decides
/// what the field holds: `adr x0, b - a` is the number `b - a`, taken as the
/// offset a number written there would be. ARM folds a `vldr`'s `=expr`,
/// where the fold decides whether the line assembles at all: an eight-byte
/// pool entry has to be a number.
#[cfg(any(feature = "x86", feature = "aarch64", feature = "arm"))]
pub(crate) fn fold_differences(cx: &mut AsmCtx<'_>, e: ExprRef) -> ExprRef {
    fold_known_distances(cx, e, false)
}

/// An immediate directive operand can also be a comparison of two
/// addresses or a name assigned a label difference. Keep the existing
/// relocation choices for instruction operands.
pub(crate) fn fold_absolute_distances(cx: &mut AsmCtx<'_>, e: ExprRef) -> ExprRef {
    fold_known_distances(cx, e, true)
}

fn fold_known_distances(cx: &mut AsmCtx<'_>, e: ExprRef, absolute: bool) -> ExprRef {
    use crate::expr::{BinOp, ExprKind, SymbolEnv, Value};
    let node = cx.exprs.get(e).clone();
    match node.kind {
        ExprKind::Binary(op, l, r) => {
            let comparison = matches!(
                op,
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge
            );
            let address = |r| {
                if let Some(pos) = expr_label_position(cx, r) {
                    return Some((pos, 0));
                }
                if !absolute {
                    return None;
                }
                let value = SymbolEnv::new(cx.exprs, cx.symbols).value(r)?;
                if value.minus.is_some() {
                    return None;
                }
                Some((symbol_position(cx, value.plus?)?, value.addend))
            };
            if (op == BinOp::Sub || (absolute && comparison))
                && let (Some((to, a)), Some((from, b))) = (address(l), address(r))
                && let Some(d) = cx.fixed_label_distance(from, to)
                && let Ok(value) = crate::expr::eval_binary(
                    op,
                    Value::abs(d.wrapping_add(a)),
                    Value::abs(b),
                    node.span,
                )
            {
                return cx.exprs.int(value.addend as u64, node.span);
            }
            let (fl, fr) = (
                fold_known_distances(cx, l, absolute),
                fold_known_distances(cx, r, absolute),
            );
            if (fl, fr) == (l, r) {
                e
            } else {
                cx.exprs.alloc(ExprKind::Binary(op, fl, fr), node.span)
            }
        }
        ExprKind::Unary(op, x) => match fold_known_distances(cx, x, absolute) {
            fx if fx == x => e,
            fx => cx.exprs.alloc(ExprKind::Unary(op, fx), node.span),
        },
        ExprKind::Modifier(name, x) => match fold_known_distances(cx, x, absolute) {
            fx if fx == x => e,
            fx => cx.exprs.alloc(ExprKind::Modifier(name, fx), node.span),
        },
        ExprKind::Sym(_) | ExprKind::SymId(_) if absolute => {
            if let Some(Value {
                plus: Some(to),
                minus: Some(from),
                addend,
            }) = SymbolEnv::new(cx.exprs, cx.symbols).value(e)
                && let (Some(to), Some(from)) = (symbol_position(cx, to), symbol_position(cx, from))
                && let Some(d) = cx.fixed_label_distance(from, to)
            {
                return cx.exprs.int(d.wrapping_add(addend) as u64, node.span);
            }
            e
        }
        _ => e,
    }
}

/// Where a label an expression names was defined, or where `.` is, with the
/// order it was defined in; see [`AsmCtx::fixed_label_distance`].
fn expr_label_position(cx: &AsmCtx<'_>, e: ExprRef) -> Option<(SectionId, u32, u32)> {
    use crate::expr::ExprKind;
    let node = cx.exprs.get(e);
    let id = match node.kind {
        ExprKind::Here => {
            let (section, frag) = cx.here();
            return Some((section, frag, u32::MAX));
        }
        ExprKind::SymId(id) => id,
        ExprKind::Sym(name) => cx.symbols.lookup(name)?,
        ExprKind::LocalRef(n, crate::lexer::LocalDir::Backward) => {
            cx.symbols.local_backward(n, node.span)?
        }
        _ => return None,
    };
    symbol_position(cx, id)
}

fn symbol_position(cx: &AsmCtx<'_>, id: SymbolId) -> Option<(SectionId, u32, u32)> {
    let (section, frag) = cx.label_position(id)?;
    Some((section, frag, cx.symbols.get(id).def_order))
}

/// [`AsmCtx::fixed_distance`], for callers outside a backend.
pub(crate) fn fixed_distance(
    sections: &[crate::section::Section],
    exprs: &ExprArena,
    symbols: &SymbolTable,
    from: (SectionId, u32),
    to: (SectionId, u32),
) -> Option<i64> {
    if from.0 != to.0 {
        return None;
    }
    let (lo, hi, sign) = if from.1 <= to.1 {
        (from.1, to.1, 1)
    } else {
        (to.1, from.1, -1)
    };
    let constant = |e| crate::expr::SymbolEnv::new(exprs, symbols).constant(e);
    let section = &sections[from.0.0 as usize];
    // Source order across subsection switches need not be layout order.
    if !section.same_run(lo, hi) {
        return None;
    }
    let frags = &section.frags;
    let mut total = 0i64;
    for f in frags.get(lo as usize..hi as usize)? {
        if f.relaxable {
            return None;
        }
        total += match &f.kind {
            FragKind::Bytes { variants, .. } if variants.len() == 1 => {
                variants[0].bytes.len() as i64
            }
            FragKind::Fill { size, .. } => *size as i64,
            FragKind::Reserve { reservation, .. } => reservation.bytes(constant).ok()?,
            FragKind::Space { size, .. } => constant(*size).filter(|n| *n >= 0)?,
            #[cfg(feature = "x86")]
            FragKind::X86Nops { spec, .. } => {
                x86::nops::Nops::bytes(constant(spec.size)).ok()? as i64
            }
            FragKind::Leb128 { value, signed, .. } => {
                let v = constant(*value)?;
                let n = if *signed {
                    crate::layout::sleb128(v).len()
                } else {
                    crate::layout::uleb128(v as u64).len()
                };
                n as i64
            }
            FragKind::Align { align, .. } if *align <= 1 => 0,
            _ => return None,
        };
    }
    Some(sign * total)
}

/// An alignment or `.org` in a code section, as the layout finally placed
/// it; see [`Architecture::layout_records`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct LayoutPlace {
    pub kind: PlaceKind,
    pub section: SectionId,
    /// The offset just past the padding, where what follows it starts.
    pub offset: u64,
    /// The fill byte the source gave, or 0 where it gave none.
    pub fill: u8,
}

/// What made a [`LayoutPlace`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub enum PlaceKind {
    /// `.align` or one of its relatives, or the padding that rounds a
    /// section up to its alignment, which is a power of two: this is the
    /// exponent.
    Align(u32),
    /// `.org`, or an assignment to `.`, with the constant part of its target
    /// (4 in `. = . + 4`, 0 in `.org label`).
    Org(i64),
}

/// A section of records about the finished layout; see
/// [`Architecture::layout_records`].
#[derive(Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct LayoutRecords {
    pub name: &'static str,
    pub bytes: Vec<u8>,
    /// The four-byte fields in `bytes` that hold where a place is, each as its
    /// offset and the index of the place: absolute references, which an
    /// object relocates against the place's section.
    pub refs: Vec<(u32, usize)>,
}

/// See [`Architecture::modifier_symbols`].
#[derive(Copy, Clone, Default, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct ModifierSymbols {
    /// The name of a symbol to add, undefined, to the object.
    pub needs: Option<&'static str>,
    /// The target is a thread-local variable.
    pub tls: bool,
    /// The relocation names the target itself on a target that would
    /// otherwise relocate it against its section; see
    /// [`Architecture::relocates_globals_by_section`]. What a GOT or PLT
    /// modifier asks for is an entry of that symbol's own, which a section
    /// symbol and an offset cannot ask the linker for.
    pub names_target: bool,
}

/// How `.lcomm` reserves an object in `.bss`; see
/// [`Architecture::local_common`].
#[derive(Copy, Clone, Debug)]
#[non_exhaustive]
#[doc(hidden)]
pub struct LocalCommon {
    /// The alignment an object gets from its size when the directive names
    /// none.
    pub align: fn(u64) -> u64,
    /// Whether `.lcomm` reads a third operand, a byte alignment. On ELF only
    /// PowerPC's GNU as and llvm-mc do; COFF's always does.
    pub takes_align: bool,
    /// The symbol's type.
    pub ty: crate::symbol::SymType,
}

impl LocalCommon {
    /// GNU as's `TC_IMPLICIT_LCOMM_ALIGNMENT`: the largest of 8, 4 and 2 that
    /// the size reaches, else 1. llvm-mc aligns nothing.
    pub const GNU: LocalCommon = LocalCommon {
        align: |size| match size {
            8.. => 8,
            4.. => 4,
            2.. => 2,
            _ => 1,
        },
        takes_align: false,
        ty: crate::symbol::SymType::Object,
    };

    /// No alignment at all, for the targets whose GNU as packs `.bss`.
    pub const PACKED: LocalCommon = LocalCommon {
        align: |_| 1,
        ..LocalCommon::GNU
    };
}

/// Keeps [`Architecture`] implementable only by the backends in this crate.
mod sealed {
    pub trait Sealed {}
}

/// One CPU architecture: everything the core asks a backend.
///
/// The trait is sealed: the backends in this crate are its only
/// implementations, obtained from [`lookup`] or [`default_arch`], so a
/// release can add methods, with or without a default body. Only the methods
/// shown here, which describe the target, are API. The rest are how the core
/// drives a backend; they are hidden and may change in any release. It is `Send` so
/// that an [`Assembler`](crate::assembler::Assembler) can be moved to a
/// worker thread.
///
/// ```compile_fail,E0603
/// struct Mine;
/// impl rsasm::arch::sealed::Sealed for Mine {}
/// ```
pub trait Architecture: sealed::Sealed + Send {
    /// Canonical name, as accepted by `--arch` and `.arch`.
    fn name(&self) -> &'static str;

    /// Alternative spellings accepted by `.arch`.
    fn aliases(&self) -> &'static [&'static str] {
        &[]
    }

    fn endian(&self) -> Endian;

    /// Width of a pointer in bytes, in the current mode.
    fn pointer_bytes(&self, state: &ArchState) -> u8;

    /// Address field width for GNU .dc.a and .cfi_escape addr().
    /// Some targets use a different size for ordinary DWARF addresses.
    #[doc(hidden)]
    fn gas_address_bytes(&self) -> u8 {
        self.pointer_bytes(&self.initial_state())
    }

    fn initial_state(&self) -> ArchState;

    /// Bits of [`ArchState::private`] that belong to a section. They start
    /// at zero in a new section and resume when its code continues.
    #[doc(hidden)]
    fn section_state_mask(&self) -> u64 {
        0
    }

    /// An explicitly opened instruction block that requires more
    /// instructions in this section when assembly ends.
    #[doc(hidden)]
    fn open_instruction_block(&self, _section_state: u64) -> Option<&'static str> {
        None
    }

    fn supports_syntax(&self, syntax: Syntax) -> bool;

    /// `EM_*` value for ELF output.
    fn elf_machine(&self) -> u16;

    /// ELF relocation type for an `size`-byte data reference, or `None` if the
    /// architecture has no such relocation (which makes an unresolved
    /// reference of that width an error).
    #[doc(hidden)]
    fn data_reloc(&self, size: u8, pcrel: bool) -> Option<u32>;

    /// Relocation for data explicitly declared unaligned. On SPARC the
    /// linker must allow unaligned access even at a currently aligned offset.
    #[doc(hidden)]
    fn unaligned_data_reloc(&self, size: u8) -> Option<u32> {
        self.data_reloc(size, false)
    }

    /// Pick an ELF relocation for a field whose encoder supplies only
    /// a layout, or a byte/word selector on its expression. Returning None
    /// leaves the field and expression intact.
    #[doc(hidden)]
    fn implicit_reloc(
        &self,
        _field: &crate::section::FixupKind,
        _selector: Option<crate::expr::UnOp>,
    ) -> Option<u32> {
        None
    }

    /// A stack of ELF relocations for a reference a single relocation
    /// cannot express. The selector, when present, has been recognised
    /// by [`Architecture::implicit_reloc`].
    #[doc(hidden)]
    fn stack_relocs(
        &self,
        _field: &crate::section::FixupKind,
        _selector: Option<crate::expr::UnOp>,
        _difference: bool,
    ) -> Option<StackRelocs> {
        None
    }

    /// Relocation type selected by a source-level `@` modifier such as
    /// `foo@PLT`. `None` means the modifier is not recognised.
    #[doc(hidden)]
    fn modifier_reloc(&self, _name: &str, _size: u8, _pcrel: bool) -> Option<u32> {
        None
    }

    /// Width of a modified field within a data directive. A smaller
    /// relocation covers the least significant bytes and the remaining
    /// bytes are zero, as in an ELF32 PowerPC `.quad x@tprel`.
    #[doc(hidden)]
    fn data_modifier_width(&self, _name: &str, size: u8) -> u8 {
        size
    }

    /// The data directives whose values carry a relocation modifier at all,
    /// spelled as the source spells them: with the dot for one of GNU as's
    /// own, without for one a dialect reads (`dc.l`).
    ///
    /// `None`, the default, is every data directive, which is how GNU as
    /// reads most targets: one `cons` serves `.long`, `.int`, `.4byte` and
    /// `.dc.l` alike, and whatever the target's `TC_CONS_FIX_NEW` reads it
    /// reads in all of them. m68k is the exception. Its `md_pseudo_table`
    /// replaces the `long` entry with an `m68k_elf_cons` of its own and
    /// leaves the other spellings to the plain `cons`, which has no `@` in
    /// its grammar, so `.int x@TLSLDO` is junk after the expression where
    /// `.long x@TLSLDO` is a thread-local offset.
    ///
    /// [`Architecture::modifier_reloc`] then says which relocation a value in
    /// one of the directives named here takes.
    #[doc(hidden)]
    fn directive_modifiers(&self) -> Option<&'static [&'static str]> {
        None
    }

    /// Whether a source-level `@` modifier is spelled in upper case and
    /// nothing else. Every GNU as port but one matches the suffix without
    /// regard to case; the m68k's compares it with `strncmp`, so `x@tlsgd`
    /// there is not a modifier at all but a `@` left in the expression, which
    /// is a syntax error.
    #[doc(hidden)]
    fn uppercase_modifiers(&self) -> bool {
        false
    }

    /// What a relocation modifier implies about the symbols of the object,
    /// beyond the relocation it selects: GNU as on x86 marks the target of a
    /// TLS modifier `STT_TLS`, and adds an undefined `_GLOBAL_OFFSET_TABLE_`
    /// for any modifier the linker needs a GOT for.
    #[doc(hidden)]
    fn modifier_symbols(&self, _name: &str) -> ModifierSymbols {
        ModifierSymbols::default()
    }

    /// The relocation a modifier selects for an instruction's fixup, which
    /// can depend on more than its size: i386 marks a `@GOT` load the linker
    /// may rewrite with a relocation of its own. The backend says so in the
    /// fixup it built. Defaults to [`Architecture::modifier_reloc`], with a
    /// name it does not know refused: a modifier that selected nothing used
    /// to leave the plain relocation behind, so `movl x@FOOBAR(%rip), %eax`
    /// quietly became an ordinary reference to `x`, which is a different
    /// program. A backend that reads its modifiers earlier answers
    /// [`FixupModifier::Encoded`] instead.
    #[doc(hidden)]
    fn fixup_modifier_reloc(&self, name: &str, kind: &crate::section::FixupKind) -> FixupModifier {
        match self.modifier_reloc(name, kind.size, kind.pcrel) {
            Some(r) => FixupModifier::Reloc(r),
            None => FixupModifier::Unknown,
        }
    }

    /// The format-neutral class a source-level `@` modifier gives the
    /// relocation of a fixup of `kind`, for a writer that does not number
    /// relocations as ELF does; see [`crate::reloc`]. `None`, the default,
    /// refuses the modifier there.
    #[doc(hidden)]
    fn modifier_class(
        &self,
        _name: &str,
        _kind: &crate::section::FixupKind,
    ) -> Option<crate::reloc::RelocClass> {
        None
    }

    /// What a source-level relocation modifier means where the value is
    /// known: in a flat binary, which has no relocation for it to choose and
    /// no linker to build what it names, and for a
    /// [`FlatModifier::Field`] modifier in an object too. Only asked about
    /// modifiers on fixups whose [`FixupKind::link`] is plain; the default
    /// refuses them all.
    ///
    /// [`FixupKind::link`]: crate::section::FixupKind::link
    #[doc(hidden)]
    fn flat_modifier(&self, _name: &str) -> FlatModifier {
        FlatModifier::LinkerOnly
    }

    /// True for a modifier whose value is the target's size rather than its
    /// address: x86's `@SIZE`, which is so far the only one.
    ///
    /// A size is a number the assembler can often settle itself, and GNU as
    /// does whenever the file both defines the symbol and keeps it to itself.
    /// Saying so here is what lets the core work that out and write the
    /// number, so a backend leaving this false always relocates.
    #[doc(hidden)]
    fn modifier_is_size(&self, _name: &str) -> bool {
        false
    }

    /// Relocation modifiers this target's GNU as writes around the whole of
    /// a data directive's value as a call, `.word pm(main)`, rather than as
    /// the `main@pm` suffix the GNU syntax otherwise uses. Only AVR has them.
    /// A name is one only where a `(` follows it, so a symbol of the same
    /// name still works; [`Architecture::modifier_reloc`] then says which
    /// relocation it picks and [`Architecture::flat_modifier`] what it
    /// computes.
    #[doc(hidden)]
    fn expr_modifiers(&self) -> &'static [&'static str] {
        &[]
    }

    /// Relocation modifiers this target's GNU as reads as a suffix in
    /// parentheses after a symbol in a data directive, `.word sym(GOT)`,
    /// rather than as the `sym@GOT` the GNU syntax otherwise uses. Only ARM
    /// has them. [`Architecture::modifier_reloc`] then says which relocation
    /// each picks, as it does for the `@` spelling.
    #[doc(hidden)]
    fn data_paren_modifiers(&self) -> &'static [&'static str] {
        &[]
    }

    /// Relocation modifiers this target's GNU as reads as a `%name(...)` call
    /// around the whole value of the data directive `directive`: AArch64's
    /// `.xword %dtprel(sym)`, which it reads in `.word`, `.long`, `.xword`
    /// and `.dword` alone. Written only in lower case, and only as the whole
    /// value. [`Architecture::modifier_reloc`] then says which relocation
    /// each picks, and in which widths. Include a leading `%` to keep the
    /// operator distinct from an `@name` suffix in the expression tree.
    #[doc(hidden)]
    fn percent_modifiers(&self, _directive: &str) -> &'static [&'static str] {
        &[]
    }

    /// The PC-relative form of `reloc` in a `size`-byte field, for
    /// `sym - label` written where the field is otherwise absolute: that is
    /// `sym` measured from the field, which is what a PC-relative relocation
    /// holds. `None` refuses the difference.
    ///
    /// The default covers the plain data relocations, which is what
    /// `.long target - .` needs. A backend adds to it where an instruction
    /// field has a pair of its own: ARM's `:lower16:` is `R_ARM_MOVW_ABS_NC`
    /// against a symbol and `R_ARM_MOVW_PREL_NC` against a difference.
    #[doc(hidden)]
    fn pcrel_reloc(&self, reloc: u32, size: u8) -> Option<u32> {
        if reloc != 0 && Some(reloc) == self.data_reloc(size, false) {
            self.data_reloc(size, true)
        } else {
            None
        }
    }

    /// The relocation a reference gets from the symbol it names rather than
    /// from its own field: GNU as relocates a four-byte ARM data reference to
    /// `_GLOBAL_OFFSET_TABLE_` as `R_ARM_BASE_PREL`, the distance from the
    /// field to the GOT, which is how position-independent ARM code finds it.
    #[doc(hidden)]
    fn reloc_for_symbol(&self, reloc: u32, _name: &str) -> u32 {
        reloc
    }

    /// Comment characters in GNU-style source. Ignored for the NASM dialect,
    /// which uses `;` on every target.
    #[doc(hidden)]
    fn comments(&self) -> CommentSyntax {
        CommentSyntax::HASH
    }

    /// The alignment unit instructions and multi-byte data need, in bytes.
    ///
    /// The 68000 raises an address error on a word or long at an odd address,
    /// so its unit is 2. Dialects that align automatically — Motorola does,
    /// GNU as does not — use this to decide how far; everyone else needs 1.
    #[doc(hidden)]
    fn align_unit(&self) -> u64 {
        1
    }

    /// The dialect a source is assumed to be in when none is named.
    ///
    /// Amiga and Atari m68k source is overwhelmingly Motorola syntax, and
    /// nobody has written 78K0 source in anything but Renesas's own; for those
    /// targets defaulting to GNU as would reject the source people have.
    fn default_dialect(&self) -> crate::lexer::Dialect {
        crate::lexer::Dialect::Gas
    }

    /// Recognises this backend's mnemonics, lowercased, for the 8-bit dialect,
    /// in which a word in the first column is a label unless it names an
    /// instruction or a directive. `None`, the default, makes every such word
    /// that is not a directive a label.
    #[doc(hidden)]
    fn mnemonics(&self) -> Option<fn(&str) -> bool> {
        None
    }

    /// Target-specific spellings in the 8-bit and Motorola dialects.
    /// `word` is lowercased. The default delegates to the dialect table.
    #[doc(hidden)]
    fn bare_word(&self, _word: &str) -> Option<BareWord> {
        None
    }

    /// Additional names allowing a prime suffix for alternate registers.
    #[doc(hidden)]
    fn primed_registers(&self) -> &'static [&'static str] {
        &[]
    }

    /// Adjusts GNU-dialect lexing beyond comment characters, for targets whose
    /// GNU as port differs: RL78's accepts `10H`, m68k's comments with `|`.
    /// Only called for the GNU dialect; the vendor dialects are fixed.
    #[doc(hidden)]
    fn tune_lexer(&self, _cfg: &mut crate::lexer::LexConfig) {}

    /// Width of `.word` in bytes.
    ///
    /// Not derivable from anything else: it is an assembler convention per
    /// target rather than a property of the instruction set. x86 keeps the
    /// 16-bit word of its 8086 origins, and so — less obviously — does
    /// PowerPC, while ARM, AArch64, RISC-V, MIPS and SPARC use 4. The default
    /// is 2 because that is the value for x86 and for every 8-bit target.
    #[doc(hidden)]
    fn word_bytes(&self) -> u8 {
        2
    }

    /// How relaxation picks the sizes of instructions with more than one
    /// encoding; see [`Relaxation`].
    #[doc(hidden)]
    fn relaxation(&self) -> Relaxation {
        Relaxation::FromLastPass
    }

    /// Whether `.short`, `.word`, `.int`, `.long` and `.quad` must each start
    /// on a boundary of their own width.
    ///
    /// SuperH's GNU as raises the section's alignment to the data's width,
    /// pads up to the boundary, and refuses the data as misaligned if that
    /// took any padding; the padding still moves everything after it while
    /// branches are sized. `.2byte`, `.4byte` and `.8byte` stay unaligned,
    /// and so do the SuperH spellings `.uaword`, `.ualong` and `.uaquad`,
    /// which a target returning true also accepts.
    #[doc(hidden)]
    fn aligns_data(&self) -> bool {
        false
    }

    /// Whether a plain number as a PC-relative target (`call 0x1000`) is an
    /// absolute address, which relocatable output must relocate against no
    /// symbol, rather than an offset into the current section.
    ///
    /// The references split on this. GNU as on x86, m68k, RL78 and RX takes
    /// the address; GNU as on SuperH, V850 and AVR, and llvm-mc everywhere
    /// except x86, measure from the start of the section, and resolve the
    /// branch, so a flat image measures it from there too. The 8-bit targets,
    /// which write no objects, take the address.
    #[doc(hidden)]
    fn pcrel_number_is_address(&self) -> bool {
        false
    }

    /// Whether a PC-relative reference to a symbol in the fixup's own section
    /// is left to the linker in relocatable output, rather than resolved.
    ///
    /// A global or weak symbol can be preempted: the linker may bind the name
    /// to a definition in another object, whether from a shared library or,
    /// for a weak one, a strong definition elsewhere. So on AArch64, ARM,
    /// PowerPC, MIPS, SPARC, RX and V850, and for calls on x86 and RISC-V, both
    /// references relocate a reference to a global or weak symbol, whatever
    /// its visibility, and resolve one to a local symbol, including a local
    /// `.set` alias of a global one; that is the default. A difference of two
    /// labels in one section is never affected: both references fold `.long
    /// weak - .` to a constant. A field no relocation can describe is
    /// resolved, unless the instruction has a larger form that one can.
    ///
    /// The ports whose reference differs override this, and every binding is
    /// checked in the `*-relocs.txt` corpora of `tools/gas-diff`,
    /// `tools/mc-diff` and `tools/xas-diff`.
    #[doc(hidden)]
    fn defers_to_linker(&self, r: &SameSectionRef<'_>) -> bool {
        r.binding != Binding::Local
    }

    /// What goes in the field of a PC-relative fixup at section offset `pc`
    /// that is relocated against a `binding` symbol in its own section, where
    /// that is not zero. A linker overwrites the field, so this only matters
    /// for matching the reference byte for byte: GNU as for V850 measures
    /// such a reference from the fixup as if the symbol were at 0, and writes
    /// `-pc`.
    #[doc(hidden)]
    fn relocated_pcrel_field(&self, _binding: Binding, _pc: u64) -> Option<i64> {
        None
    }

    /// The relocation pair, adding one symbol and subtracting another, that
    /// a data field holding a difference the file cannot fold is written as,
    /// if the target has one.
    ///
    /// Without one, only `sym - label` with the label in the field's own
    /// section can be relocated, as `sym` relative to the field. RISC-V's
    /// linker relaxation needs every difference it cannot see through kept as
    /// its two symbols, so llvm-mc writes `R_RISCV_ADD32`/`R_RISCV_SUB32` for
    /// that one too, and for a difference across sections.
    ///
    /// The width decides it for most fields, which is why MSP430 reads
    /// nothing else; a field that shares its bytes with something the
    /// relocation must not disturb needs a pair that sets the field rather
    /// than adding to it, and RISC-V tells those apart by
    /// [`FixupKind::reloc`](crate::section::FixupKind::reloc).
    #[doc(hidden)]
    fn difference_relocs(&self, _kind: &crate::section::FixupKind) -> Option<(u32, u32)> {
        None
    }

    /// A relocation on an already written distance between code labels.
    /// For AVR a field in another section stores `end - start + addend`.
    /// The linker recovers `start` from the field and a marker on `end`
    /// plus the addend, and updates the distance when it shortens code.
    #[doc(hidden)]
    fn difference_marker(&self, _kind: &crate::section::FixupKind) -> Option<u32> {
        None
    }

    /// Whether the subtrahend's relocation of a
    /// [`difference_relocs`](Architecture::difference_relocs) pair comes
    /// first. GNU as for MSP430 writes `R_MSP430_SYM_DIFF` before the value's
    /// relocation; llvm-mc for RISC-V writes `ADD` before `SUB`.
    #[doc(hidden)]
    fn difference_subtrahend_first(&self) -> bool {
        false
    }

    /// The relocations, subtracting and then setting a value, that a
    /// `.uleb128` of a difference of two labels in one section with
    /// `symbols_in` flags is left to the linker as, where the target leaves
    /// it at all. GNU as for MSP430 writes `R_MSP430_GNU_SUB_ULEB128` and
    /// `R_MSP430_GNU_SET_ULEB128` for one whose labels are in code, which its
    /// linker may relax; the value the file computes stays in the field.
    ///
    /// `code_moves` says whether a linker may delete bytes between the two
    /// labels, which is what RISC-V reads instead of the section's flags; see
    /// [`Architecture::moves_code`].
    #[doc(hidden)]
    fn uleb128_difference_relocs(
        &self,
        _symbols_in: &crate::section::SectionFlags,
        _code_moves: bool,
    ) -> Option<(u32, u32)> {
        None
    }

    /// Whether a difference of two labels in one section, in a field of
    /// `kind`, is still left to the linker as a
    /// [`difference_relocs`](Architecture::difference_relocs) pair rather
    /// than folded. `symbols_in` is the flags of the labels' section. GNU as
    /// for MSP430 keeps every difference of labels in code as a pair, since
    /// its linker may relax the code between them.
    ///
    /// `code_moves` says whether a linker may delete bytes between the two
    /// labels, which llvm-mc works out and acts on for RISC-V; see
    /// [`Architecture::moves_code`].
    #[doc(hidden)]
    fn defers_difference(
        &self,
        _kind: &crate::section::FixupKind,
        _symbols_in: &crate::section::SectionFlags,
        _code_moves: bool,
    ) -> bool {
        false
    }

    /// Whether a `.sleb128` of a difference the linker would have to work out
    /// is refused rather than written as the distance it is here.
    ///
    /// The pair a `.uleb128` leaves such a difference as sets an unsigned
    /// value, so nothing can describe a signed one. GNU as for RISC-V refuses
    /// the expression, as llvm-mc does; GNU as for MSP430 folds it and writes
    /// a number its own linker may then make wrong.
    #[doc(hidden)]
    fn refuses_signed_leb128_difference(&self) -> bool {
        false
    }

    /// Whether a relaxing linker may change the size of the sequence this
    /// fixup belongs to, so that the distance across it is not known until
    /// the link.
    ///
    /// Used for differences of labels and generated DWARF records. For
    /// MSP430 the linker can grow or shrink a branch. For RISC-V it is a fixup
    /// the object itself marks as the linker's to rewrite, a branch or jump
    /// left to the linker for the same reason, and the alignment
    /// `R_RISCV_ALIGN` hands over.
    #[doc(hidden)]
    fn moves_code(&self, _kind: &crate::section::FixupKind) -> bool {
        false
    }

    /// The field a call frame address advance goes in, for a target whose
    /// linker works the advance out: `bits` of a `size`-byte field hold it,
    /// the rest being the `DW_CFA_advance_loc` opcode it shares its first
    /// byte with.
    ///
    /// RISC-V is the one target that has these. The advance is a difference
    /// of two labels, so the relocation is the first of a
    /// [`difference_relocs`](Architecture::difference_relocs) pair, and it
    /// sets the field rather than adding to it: `R_RISCV_SET6` for the
    /// six bits packed beside the opcode, `R_RISCV_SET8` and its relatives
    /// for the wider forms.
    #[doc(hidden)]
    fn cfa_advance_field(&self, _size: u8, _bits: u8) -> Option<crate::section::FixupKind> {
        None
    }

    /// Whether a relocation against a global symbol defined in this object
    /// names the symbol's section plus an offset, as one against a local
    /// label does, rather than the symbol. GNU as for m68k does this for all
    /// but weak symbols.
    #[doc(hidden)]
    fn relocates_globals_by_section(&self) -> bool {
        false
    }

    /// The relocation to write for a PC-relative `reloc` that names a local
    /// label's section. GNU as for x86 writes a `call` to a local label as
    /// `PC32` rather than `PLT32`, there being no PLT entry to go through.
    #[doc(hidden)]
    fn section_relative_reloc(&self, reloc: u32) -> u32 {
        reloc
    }

    /// The alignment a section is given when it is created, before anything
    /// in it asks for more.
    ///
    /// This shows as `sh_addralign` in an object, and as where the section
    /// starts in a flat image. The references decide it mostly by name, and
    /// not all of them agree: llvm-mc aligns `.text` on every target, every
    /// executable section on AArch64, and `.data` and `.bss` too on MIPS,
    /// while GNU as aligns `.text`, `.data` and `.bss` on m68k, `.text` alone
    /// on MIPS and RISC-V, and on ARM and AArch64 whatever section an
    /// instruction is assembled into. Where both references exist, the one
    /// whose harness checks the target wins; each override says which.
    #[doc(hidden)]
    fn section_align(
        &self,
        _state: &ArchState,
        _name: &str,
        _flags: &crate::section::SectionFlags,
    ) -> u64 {
        1
    }

    /// Target-specific ELF `.section` flag letters, such as PowerPC VLE's `v`.
    #[doc(hidden)]
    fn elf_section_flags(&self, _letters: &str) -> u64 {
        0
    }

    /// `e_flags` for ELF output, given the state at the end of the source.
    #[doc(hidden)]
    fn elf_flags(&self, _state: &ArchState) -> u32 {
        0
    }

    /// `EI_OSABI` for ELF output. BFD writes `ELFOSABI_STANDALONE` for
    /// MSP430; everything else here is `ELFOSABI_NONE`.
    #[doc(hidden)]
    fn elf_osabi(&self) -> u8 {
        0
    }

    /// The sections the target's reference assembler writes into every
    /// object of its own accord, given the state at the end of the source:
    /// what the object needs of a linker and a loader rather than what the
    /// source put in it. MSP430's `.MSP430.attributes` records the
    /// instruction set and the memory model, ARM's `.ARM.attributes` the CPU
    /// and its floating-point unit, RISC-V's `.riscv.attributes` the ISA
    /// string, MIPS's `.reginfo` which registers the code touches, and
    /// V850's `.note.renesas` the ABI its objects may be linked with.
    ///
    /// An [`AttrBody::Tags`] section is encoded by the core, which also
    /// applies what `.eabi_attribute`, `.attribute` and `.gnu_attribute`
    /// asked for; see [`Request::Attribute`].
    #[doc(hidden)]
    fn elf_attributes(&self, _state: &ArchState) -> Vec<AttrSection> {
        Vec::new()
    }

    /// Undefined symbols an object refers to because it has a section of
    /// this name: GNU as for MSP430 adds `__crt0_movedata` for `.data` and
    /// `__crt0_init_bss` for `.bss`, so that the C runtime's code for setting
    /// each up is only linked in where some object needs it. Asked when a
    /// `.section` directive names the section, and again at the end for each
    /// section with contents.
    #[doc(hidden)]
    fn section_symbols(&self, _name: &str) -> &'static [&'static str] {
        &[]
    }

    /// Runtime symbols needed even if the source contains no data sections.
    /// The MSP430 linker may place data in high memory on its own.
    #[doc(hidden)]
    fn runtime_symbols(&self, _state: &ArchState) -> &'static [&'static str] {
        &[]
    }

    /// Undefined symbols `.comm` and `.lcomm` refer to, for the same reason
    /// as [`Architecture::section_symbols`].
    #[doc(hidden)]
    fn common_symbols(&self) -> &'static [&'static str] {
        &[]
    }

    /// How `.lcomm` lays out what it reserves in an ELF object. Every ELF
    /// target's GNU as aligns an object to 8, 4 or 2 bytes by its size, as
    /// [`LocalCommon::GNU`] does, except where the target overrides that:
    /// AVR, MSP430 and Z80 pack `.bss`, and PowerPC aligns every object to 8 and
    /// leaves its symbol untyped. llvm-mc packs `.bss` on every target, and
    /// GNU as is followed here, since the object the linker then places is
    /// the one the assembler of a GNU toolchain aligned. A COFF object
    /// follows llvm-mc, as it does in everything else.
    ///
    /// A `.comm` of a symbol `.local` named first is reserved the same way
    /// but aligned only as the directive asks, by both references; and a
    /// global `.comm` that names no alignment is given one by the core, the
    /// same on every ELF target.
    #[doc(hidden)]
    fn local_common(&self) -> LocalCommon {
        LocalCommon::GNU
    }

    /// Whether a relocation of type `reloc` keeps its addend in the relocated
    /// field, given whether the object's relocation sections are `RELA`.
    ///
    /// Under `REL` there is nowhere else to put it. A `RELA` target normally
    /// writes it into the entry and leaves the field zero, but the SuperH
    /// relocations are `partial_inplace` in BFD, whose linker then reads the
    /// field and ignores the entry's addend; GNU as writes both accordingly.
    #[doc(hidden)]
    fn addend_in_field(&self, _reloc: u32, rela: bool) -> bool {
        !rela
    }

    /// What a relocation of type `reloc` whose addend lives in its field
    /// (see [`Architecture::addend_in_field`]) writes there, given the addend
    /// and the value of the symbol the relocation names: its offset in its
    /// section where it is defined, zero where it is undefined or common.
    /// `local` says the reference names a defined local symbol, including
    /// a section symbol.
    ///
    /// Normally the addend. GNU as for ARM leaves the symbol's value in the
    /// field of some thread-local relocations as well; see `Arm::rel_field`,
    /// and MIPS writes `R_MIPS_GOT16`'s addend as a high half where the
    /// target is local; see `Mips::rel_field`.
    #[doc(hidden)]
    fn rel_field(&self, _reloc: u32, addend: i64, _symbol_value: i64, _local: bool) -> i64 {
        addend
    }

    /// Whether a `RELA` relocation of type `reloc` against a label defined in
    /// the file also leaves the label's value in the field, as well as in the
    /// entry's addend.
    ///
    /// GNU as for RX resolves the field as far as it can, which for a label
    /// in the object is all the way; against an undefined symbol it leaves
    /// the field zero. [`Architecture::addend_in_field`] takes precedence.
    #[doc(hidden)]
    fn local_value_in_field(&self, _reloc: u32) -> bool {
        false
    }

    /// The relocation to write for one of type `reloc` at offset `offset` in
    /// its section, for targets that have a variant for a field off its
    /// natural boundary: llvm-mc's SPARC writer uses `R_SPARC_UA32` for a
    /// four-byte field not on a multiple of four.
    #[doc(hidden)]
    fn reloc_at(&self, reloc: u32, _offset: u64) -> u32 {
        reloc
    }

    /// Whether a relocation of type `reloc` against a local label names the
    /// label itself rather than its section plus an offset.
    ///
    /// A linker reads the two the same, but under `REL` the offset lives in
    /// the relocated field, so the bytes differ: llvm-mc's ARM writer names
    /// the label for everything but `R_ARM_ABS32` and `R_ARM_PREL31`, and
    /// leaves the field zero.
    #[doc(hidden)]
    fn relocates_with_label(&self, _reloc: u32) -> bool {
        false
    }

    /// Whether `.align n` means 2^n bytes rather than n.
    ///
    /// GNU as decides this per target, for historical reasons only: x86 ELF,
    /// SPARC, m68k and RX count bytes, while ARM, AArch64, RISC-V, MIPS,
    /// PowerPC, RL78, V850 and SuperH count low-order zero bits. `.balign` and
    /// `.p2align` mean the same everywhere.
    #[doc(hidden)]
    fn align_is_log2(&self) -> bool {
        false
    }

    /// How an alignment in a code section is left to a linker that may delete
    /// instructions out from under it, for a target with linker relaxation:
    /// the boundary the assembler still reaches itself, and the fixup that
    /// asks the linker for the rest. `None`, the default, means the assembler
    /// aligns the section itself, which is right wherever nothing shortens a
    /// section after it is written.
    ///
    /// RISC-V is the one target that needs it. A relaxing linker deletes
    /// instructions, so an offset the assembler aligned is no longer aligned
    /// by the time the program runs; GNU as therefore emits the most padding
    /// the alignment could ever need and an `R_RISCV_ALIGN` saying how much
    /// of it the linker may take back. The assembler still aligns to the
    /// width of the shortest instruction, which no relaxation changes, since
    /// the padding it writes has to start on an instruction boundary.
    ///
    /// The padding is `align - unit` bytes of [`Architecture::nop_fill`], and
    /// the fixup goes at the start of it with `align - unit` as its value.
    /// Only a relocatable object can carry one.
    #[doc(hidden)]
    fn align_reloc(
        &self,
        _state: &ArchState,
        _align: u64,
    ) -> Option<(u64, crate::section::FixupKind)> {
        None
    }

    /// Whether GNU as rounds the end of a section with these flags up to the
    /// section's alignment.
    ///
    /// The Renesas ports (RL78, RX, V850) round every section, SuperH only
    /// code sections; the padding counts towards the section's size, so a
    /// linker placing the next object's section sees it.
    #[doc(hidden)]
    fn pads_section_tail(&self, _flags: &crate::section::SectionFlags) -> bool {
        false
    }

    /// Whether the target's own end-of-code alignment still applies
    /// with GNU `--no-pad-sections`.
    #[doc(hidden)]
    fn requires_section_tail(&self) -> bool {
        false
    }

    /// The most a section tail is padded to, where
    /// [`Architecture::pads_section_tail`] pads it at all. ARM's GNU as pads
    /// code to its alignment only up to a word.
    #[doc(hidden)]
    fn section_tail_align_limit(&self) -> u64 {
        u64::MAX
    }

    /// Whether no-op padding is for the state the last instruction before it
    /// was assembled in, rather than the state in force where the padding is
    /// written. GNU as's ARM port pads so (its PR 9814), so that padding
    /// after Thumb code is Thumb no-ops even once `.arm` has been seen; its
    /// x86 port pads for the mode in force. See `Section::nop_state`.
    #[doc(hidden)]
    fn pads_as_last_instruction(&self) -> bool {
        false
    }

    /// The mapping symbol that marks code this backend emits in `state`, and
    /// the alignment in bytes such code gives its section, for a target whose
    /// ELF objects mark code and data apart: ARM's `$a` and `$t`. `None`, the
    /// default, for a target that does not.
    ///
    /// Where the marks go follows GNU as's ARM port; see
    /// `Assembler::map_code`.
    #[doc(hidden)]
    fn code_mapping(&self, _state: &ArchState) -> Option<(&'static str, u64)> {
        None
    }

    /// The mapping symbol that marks data, for a target with
    /// [`Architecture::code_mapping`].
    #[doc(hidden)]
    fn data_mapping(&self) -> &'static str {
        "$d"
    }

    /// Whether alignment padding written as zeros in a code section counts
    /// as code for the mapping symbols. GNU as decides this per target:
    /// `aarch64_init_frag` marks such a fragment as instructions, where
    /// `arm_init_frag` marks it as data. It shows between the runs of a
    /// literal pool, which are aligned to each run's width.
    #[doc(hidden)]
    fn align_padding_is_code(&self) -> bool {
        false
    }

    /// How the core lays out this backend's literal pools; see
    /// [`LiteralPool`] and the crate's `literals` module.
    #[doc(hidden)]
    fn literal_pool(&self) -> LiteralPool {
        LiteralPool::ByWidth
    }

    /// Bits to record on a label as it is defined, in the backend's own
    /// terms, from the state it is defined in: ARM marks a label in Thumb
    /// code, and the one a `.thumb_func` names. `name` is the label's, and
    /// `in_code` whether its section is executable.
    #[doc(hidden)]
    fn label_flags(&self, _state: &mut ArchState, _name: &str, in_code: bool) -> u8 {
        self.section_label_flags(in_code)
    }

    /// Flags shared by source labels and labels created during DWARF
    /// emission, when the source's instruction state is no longer available.
    #[doc(hidden)]
    fn section_label_flags(&self, _in_code: bool) -> u8 {
        0
    }

    /// Whether `name` is a directive the target spells instead of `.set`, and
    /// the [`Architecture::label_flags`] bits it puts on the alias: ARM's
    /// `.thumb_set`, whose alias is a Thumb function however its value was
    /// written, so that a call through it lands in Thumb state.
    #[doc(hidden)]
    fn alias_directive(&self, _name: &str) -> Option<u8> {
        None
    }

    /// The type and value an ELF symbol table gives a symbol with these
    /// label flags: an ARM Thumb function is `STT_FUNC` with its low bit set.
    #[doc(hidden)]
    fn elf_symbol(
        &self,
        _flags: u8,
        ty: crate::symbol::SymType,
        _defined: bool,
        value: u64,
    ) -> (crate::symbol::SymType, u64) {
        (ty, value)
    }

    /// Whether a relocation against this local label names the label rather
    /// than its section: an ARM linker needs to see a function symbol, to
    /// know which instruction set it is in.
    #[doc(hidden)]
    fn keeps_reloc_symbol(&self, _flags: u8, _ty: crate::symbol::SymType) -> bool {
        false
    }

    /// Whether a zero-addend reference to an entry in an ELF `SHF_MERGE`
    /// section must keep the entry's label for this relocation.
    #[doc(hidden)]
    fn keeps_merge_reloc_symbol(&self, _reloc: u32) -> bool {
        false
    }

    /// What an ARM linker adds to a symbol's value in a field of relocation
    /// type `reloc`, which a flat binary has to add itself: the low bit of a
    /// Thumb function's address.
    #[doc(hidden)]
    fn link_bias(&self, _reloc: u32, _flags: u8, _ty: crate::symbol::SymType) -> i64 {
        0
    }

    /// For a fixup whose [`LinkValue`](crate::section::LinkValue) is
    /// `Interwork(class)`, what the instruction becomes given its target:
    /// an ARM `bl` to a Thumb function is a `blx`, and a branch to a function
    /// in the other instruction set, which only a linker can make reach,
    /// keeps its relocation. `class` is the backend's own.
    #[doc(hidden)]
    fn interwork(&self, _class: u8, _target: &InterworkTarget) -> Interwork {
        Interwork::AsWritten
    }

    /// A section describing where the code sections were padded, for a
    /// linker that deletes code and has to keep those places where they
    /// belong: GNU as for AVR, preparing an object for linker relaxation,
    /// writes every `.align` and `.org` in a code section to `.avr.prop`.
    /// Given each of them in every executable section, section by section in
    /// order (the padding that rounds a section's end up to its alignment
    /// included), the backend returns the section to add, or `None` — the
    /// default — to add none. Only asked for relocatable output.
    #[doc(hidden)]
    fn layout_records(&self, _places: &[LayoutPlace]) -> Option<LayoutRecords> {
        None
    }

    /// Padding for `.align` in an executable section: real no-ops where the
    /// architecture has them, so padding stays executable.
    #[doc(hidden)]
    fn nop_fill(&self, state: &ArchState, len: u64) -> Vec<u8>;

    /// Assembles one instruction. Returns the candidate encodings, smallest
    /// first; layout picks among them. Returns `None` after reporting a
    /// diagnostic.
    #[doc(hidden)]
    fn assemble(&self, cx: &mut AsmCtx<'_>, insn: &InsnRequest<'_>) -> Option<Vec<Variant>>;

    /// Complete pending instruction sequences before layout or a backend
    /// switch. Each entry names its original section, the triggering source
    /// span and the bytes to append. MSP430 can need a trailing NOP even
    /// when there is no next instruction.
    #[doc(hidden)]
    fn finish_instructions(
        &self,
        _state: &ArchState,
        _diags: &mut DiagBag,
    ) -> Vec<(SectionId, Span, Vec<u8>)> {
        Vec::new()
    }

    /// Whether an instruction's operands refer to the instruction's own
    /// address without spelling it `.`, so that [`Architecture::assemble`]
    /// may build `ExprKind::Here` nodes for
    /// it. SuperH's `@(8,pc)` means `. + 8`.
    #[doc(hidden)]
    fn operands_use_location(&self, _interner: &Interner, _operands: &[Token]) -> bool {
        false
    }

    /// What this target's DWARF sections look like: whose conventions they
    /// follow, the line table's instruction unit and the CIE's constants.
    ///
    /// The object format is part of the question, unlike the relocation
    /// numbering: which reference writes DWARF for a target depends on the
    /// format — there is no GNU as for Mach-O and no llvm-mc for m68k — and
    /// the two write different CIEs. Only the targets that come out as
    /// something other than ELF have to read it.
    ///
    /// The default is a line table in GNU as's conventions counted in bytes,
    /// with no call frame information, which is what GNU as has for the
    /// targets where it has none (RX, RL78, V850) and what is safe for a
    /// target no reference writes DWARF for.
    #[doc(hidden)]
    fn dwarf(
        &self,
        _state: &ArchState,
        _format: crate::output::Format,
    ) -> crate::dwarf::DwarfTarget {
        crate::dwarf::DwarfTarget::lines_only(crate::dwarf::Flavor::Gnu, 1)
    }

    /// The Mach-O compact unwind word describing a frame whose `.cfi_*`
    /// directives became `insns`, where the machine has such a word
    /// (`MCAsmBackend::generateCompactUnwindEncoding`).
    ///
    /// Darwin's linker reads one word per frame from `__LD,__compact_unwind`
    /// and goes to the frame table only for a word that says to, so the word
    /// is what decides whether `__TEXT,__eh_frame` is written at all.
    /// `canonical_personality` is whether the frame's personality routine is
    /// one of the two the format keeps a slot for, which is the only thing
    /// outside the instructions that the word depends on.
    ///
    /// The default is `None`: the machine has no compact unwind table, and
    /// every frame is described in the frame table alone.
    #[doc(hidden)]
    fn macho_compact_unwind(
        &self,
        _insns: &[crate::dwarf::cfi::Insn],
        _canonical_personality: bool,
    ) -> Option<u32> {
        None
    }

    /// The number `.debug_frame` gives a register a `.cfi_*` directive
    /// named, where that is not the number the unwinding tables give it.
    ///
    /// A register in a `.cfi_*` directive is read in the numbering the
    /// exception tables use, and llvm-mc maps it back when it writes
    /// `.debug_frame` (`MCRegisterInfo::getDwarfRegNumFromDwarfEHRegNum`).
    /// The default is the number as it stands, which is right for every
    /// target with one numbering; Darwin's i386 is the one here with two.
    #[doc(hidden)]
    fn dwarf_debug_register(&self, _format: crate::output::Format, reg: u32) -> u32 {
        reg
    }

    /// Where the line table row of an instruction goes, as a distance back
    /// from the instruction's end, given its smallest encoding; `None`, the
    /// default, puts it at the start.
    ///
    /// GNU as's RX port records the row after it has written the
    /// instruction, measuring back from the end by the offset of the
    /// instruction's last relocated field rather than by its length, and a
    /// relaxed branch is longer by then; see `Rx::dwarf_row_back`.
    #[doc(hidden)]
    fn dwarf_row_back(&self, _smallest: &Variant) -> Option<u32> {
        None
    }

    /// The DWARF register number of a register named in a `.cfi_*`
    /// directive, lowercased and spelled as the source wrote it, with any
    /// prefix such as `%` or `$` still on.
    ///
    /// The object format is part of the question, as it is for
    /// [`Architecture::dwarf`]: a target's unwinding numbers are whatever the
    /// ABI that reads them says, and Darwin's i386 numbers two of the
    /// registers differently from the psABI.
    #[doc(hidden)]
    fn dwarf_register(
        &self,
        _state: &ArchState,
        _format: crate::output::Format,
        _name: &str,
    ) -> Option<u32> {
        None
    }

    /// Whether `name` (lowercased) could be one of this backend's
    /// instructions. NASM source may write a label without a colon, and a
    /// first word that is not an instruction is taken as one; a backend that
    /// cannot tell says yes, which makes the colon required.
    #[doc(hidden)]
    fn is_mnemonic(&self, _name: &str) -> bool {
        true
    }

    /// Handles an architecture-specific directive such as `.code64`. Returns
    /// false if the name is not one of this backend's directives.
    #[doc(hidden)]
    fn directive(&self, _cx: &mut AsmCtx<'_>, _name: &str, _cur: &mut Cursor<'_>) -> bool {
        false
    }

    /// Whether `.arch` — or `.cpu`, when `cpu` is set — naming this selects a
    /// CPU of this backend's own rather than switching to another backend,
    /// and records it in `state`. ARM's `.arch armv6` and `.cpu cortex-a8`
    /// name one of GNU as's ARM CPUs, and AArch64's `.arch armv8.5-a+memtag`
    /// one of its architectures, which decides what the object says it was
    /// built for and, on both, which instructions assemble; everywhere else
    /// `.arch` names a target and this stays `Ok(false)`. Asked before the
    /// name is looked up as a target, so a backend must claim only the names
    /// its reference assembler gives the directive.
    ///
    /// The `Err` is for a name the backend claims and then finds fault with,
    /// which is what an unknown `+name` suffix after an architecture it does
    /// know is; the caller reports it against the directive.
    #[doc(hidden)]
    fn selects_cpu(&self, _state: &mut ArchState, _name: &str, _cpu: bool) -> Result<bool, String> {
        Ok(false)
    }

    /// What `-march=`, `-mcpu=` or `-mfpu=` on the command line selects.
    ///
    /// GNU as's options are not the directives of the same name, so this is
    /// not [`Architecture::selects_cpu`]: `-march=armv7-a+mp` takes the
    /// extension suffixes that `.arch` refuses, and `-mfpu=neon` merges the
    /// unit into the CPU's own where `.fpu neon` replaces it. The `Err` is
    /// the diagnostic, which says what was wrong with the name — or, by
    /// default, that this backend has no such option.
    #[doc(hidden)]
    fn select_option(
        &self,
        _state: &mut ArchState,
        opt: CpuOption,
        _name: &str,
    ) -> Result<(), String> {
        Err(format!(
            "`{}` is not an option of the {} backend",
            opt.flag(),
            self.name()
        ))
    }

    /// Apply a target flag before assembling the first statement.
    /// Return false if the target does not support this flag.
    #[doc(hidden)]
    fn select_flag(&self, _state: &mut ArchState, _flag: TargetFlag) -> bool {
        false
    }

    /// Words that define a symbol where a label would go, beyond the `EQU`
    /// family every vendor dialect has: the MCS-51's `BIT`, `DATA`, `CODE`,
    /// `IDATA` and `XDATA`, which give a name a value and, on a real MCS-51
    /// toolchain, an address space with it. Consulted only in the 8-bit
    /// dialect, and only for a word that is not one of this backend's
    /// instructions.
    #[doc(hidden)]
    fn equates(&self) -> &'static [&'static str] {
        &[]
    }

    /// Source assembled ahead of the input the first time this backend is
    /// active, in `dialect`: names its reference assemblers predefine, such
    /// as the MCS-51's register names. Empty for most backends.
    #[doc(hidden)]
    fn prelude(&self, _dialect: crate::lexer::Dialect) -> String {
        String::new()
    }

    /// Whether `A.B` in an expression selects a bit of the byte at `A`, as it
    /// does on the MCS-51; see `expr::BinOp::BitAddr`. Off
    /// everywhere else, so `.` keeps its usual meaning.
    #[doc(hidden)]
    fn bit_addressing(&self) -> bool {
        false
    }

    /// Whether the lexer should separate the byte and bit number in
    /// `A.B`. The SPC700 uses this syntax only in bit instructions.
    #[doc(hidden)]
    fn bit_operands(&self) -> bool {
        self.bit_addressing()
    }

    /// Whether the 8-bit dialect uses Intel's 16-bit word operators and
    /// byte operand range, as on the 8080 and 8085.
    #[doc(hidden)]
    fn intel_word_operators(&self) -> bool {
        false
    }
}

/// Looks up a backend by canonical name or alias.
pub fn lookup(name: &str) -> Option<Box<dyn Architecture>> {
    let lower = name.to_ascii_lowercase();
    #[cfg(feature = "x86")]
    if let Some(a) = x86::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "aarch64")]
    if let Some(a) = aarch64::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "arm")]
    if let Some(a) = arm::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "riscv")]
    if let Some(a) = riscv::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "powerpc")]
    if let Some(a) = powerpc::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "mips")]
    if let Some(a) = mips::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "sparc")]
    if let Some(a) = sparc::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "retro")]
    if let Some(a) = motorola::lookup(&lower).or_else(|| retro::lookup(&lower)) {
        return Some(a);
    }
    #[cfg(feature = "m68k")]
    if let Some(a) = m68k::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "v850")]
    if let Some(a) = v850::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "rl78")]
    if let Some(a) = rl78::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "rx")]
    if let Some(a) = rx::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "superh")]
    if let Some(a) = superh::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "k78")]
    if let Some(a) = k78::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "avr")]
    if let Some(a) = avr::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "retro")]
    if let Some(a) = classic::lookup(&lower) {
        return Some(a);
    }
    #[cfg(feature = "msp430")]
    if let Some(a) = msp430::lookup(&lower) {
        return Some(a);
    }
    let _ = lower;
    None
}

/// Every architecture name this build can assemble, for `--list-arch` and for
/// the "unknown architecture" diagnostic.
pub fn available() -> Vec<&'static str> {
    // `mut` is only needed when at least one backend feature is on.
    #[allow(unused_mut)]
    let mut v = Vec::new();
    #[cfg(feature = "x86")]
    v.extend_from_slice(x86::NAMES);
    #[cfg(feature = "aarch64")]
    v.extend_from_slice(aarch64::NAMES);
    #[cfg(feature = "arm")]
    v.extend_from_slice(arm::NAMES);
    #[cfg(feature = "riscv")]
    v.extend_from_slice(riscv::NAMES);
    #[cfg(feature = "powerpc")]
    v.extend_from_slice(powerpc::NAMES);
    #[cfg(feature = "mips")]
    v.extend_from_slice(mips::NAMES);
    #[cfg(feature = "sparc")]
    v.extend_from_slice(sparc::NAMES);
    #[cfg(feature = "retro")]
    v.extend_from_slice(retro::NAMES);
    #[cfg(feature = "retro")]
    v.extend(motorola::names());
    #[cfg(feature = "m68k")]
    v.extend_from_slice(m68k::NAMES);
    #[cfg(feature = "v850")]
    v.extend_from_slice(v850::NAMES);
    #[cfg(feature = "rl78")]
    v.extend_from_slice(rl78::NAMES);
    #[cfg(feature = "rx")]
    v.extend_from_slice(rx::NAMES);
    #[cfg(feature = "superh")]
    v.extend_from_slice(superh::NAMES);
    #[cfg(feature = "k78")]
    v.extend_from_slice(k78::NAMES);
    #[cfg(feature = "avr")]
    v.extend_from_slice(avr::NAMES);
    #[cfg(feature = "msp430")]
    v.extend_from_slice(msp430::NAMES);
    #[cfg(feature = "retro")]
    v.extend(classic::TARGETS.iter().map(|t| t.name));
    v
}

/// The backend used when nothing is specified: the host architecture if this
/// build supports it, else the first available one.
pub fn default_arch() -> Option<Box<dyn Architecture>> {
    let host = match (std::env::consts::ARCH, cfg!(target_endian = "little")) {
        ("powerpc64", true) => "powerpc64le",
        ("mips" | "mips32r6", true) => "mipsel",
        ("mips64" | "mips64r6", true) => "mips64el",
        ("mips32r6", false) => "mips",
        ("mips64r6", false) => "mips64",
        (name, _) => name,
    };
    lookup(host).or_else(|| available().first().and_then(|n| lookup(n)))
}
