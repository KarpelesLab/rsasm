//! x86 register names and properties.

use std::borrow::Cow;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum RegClass {
    /// General purpose, addressed through ModRM/SIB.
    Gpr,
    /// `ah`/`ch`/`dh`/`bh`: encoded as GPR numbers 4-7 but unusable with REX.
    GprHigh,
    Segment,
    /// The `rip` pseudo-register, only valid as a memory base.
    Rip,
    /// GAS `eiz` and `riz` request SIB index 100 without an extension bit.
    NoIndex,
    Xmm,
    /// AVX 256-bit vector registers.
    Ymm,
    /// AVX-512 512-bit vector registers.
    Zmm,
    /// AVX-512 opmask registers `k0`-`k7`.
    Mask,
    /// AMX tile registers `tmm0`-`tmm7`.
    Tmm,
    /// Intel MPX bounds registers.
    Bnd,
    Mmx,
    Control,
    Debug,
    /// Test register field, narrowed to the implemented registers by CPU profiles.
    Test,
    /// x87 stack registers.
    St,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Reg {
    pub class: RegClass,
    /// Encoding number, up to 31 for APX GPRs and `xmm`/`ymm`/`zmm`.
    pub num: u8,
    /// Width in bytes.
    pub size: u8,
    /// True for `spl`/`bpl`/`sil`/`dil`, which only exist when a REX prefix is
    /// present. Without REX those encodings mean `ah`/`ch`/`dh`/`bh`.
    pub rex_required: bool,
}

impl Reg {
    pub fn is_gpr(&self) -> bool {
        matches!(self.class, RegClass::Gpr | RegClass::GprHigh)
    }

    /// True for `xmm`/`ymm`/`zmm`, the three classes that share one register
    /// file and one set of encoding extension bits.
    pub fn is_vector(&self) -> bool {
        matches!(self.class, RegClass::Xmm | RegClass::Ymm | RegClass::Zmm)
    }

    /// True if the register number needs the extension bit in REX.
    ///
    /// `xmm16`-`xmm31` answer true as well, but REX cannot reach them: only
    /// EVEX has the fourth and fifth bits. The encoder rejects them before it
    /// gets as far as building a REX byte.
    #[allow(dead_code)]
    pub fn needs_rex_ext(&self) -> bool {
        self.num >= 8
    }

    /// True for the upper half of the EVEX register file, which needs the
    /// `R'`/`V'`/`X` bits that only EVEX supplies.
    pub fn needs_evex_ext(&self) -> bool {
        self.num >= 16
    }

    /// True for APX's `r16`-`r31`, whose fourth number bit only the REX2
    /// prefix and the extended EVEX one carry.
    pub fn needs_rex2(&self) -> bool {
        self.is_gpr() && self.num >= 16
    }

    /// x86 forbids `rsp`/`esp` as a SIB index. A vector register is legal
    /// there only in the VSIB form used by gather and scatter, which the
    /// encoder checks separately.
    pub fn valid_index(&self) -> bool {
        match self.class {
            RegClass::Gpr => !(self.num == 4 && self.size >= 4),
            RegClass::NoIndex | RegClass::Xmm | RegClass::Ymm | RegClass::Zmm => true,
            _ => false,
        }
    }
}

/// Derive both directions from the same list of unnumbered registers.
/// Matching these short names directly keeps the operand parser free
/// of runtime table construction and hashing.
macro_rules! named_registers {
    ($(($name:literal, $class:ident, $num:literal, $size:literal, $rex:literal)),+ $(,)?) => {
        fn named(name: &str) -> Option<Reg> {
            match name {
                $($name => Some(Reg {
                    class: RegClass::$class, num: $num, size: $size, rex_required: $rex,
                }),)+
                _ => None,
            }
        }

        fn named_spelling(r: Reg) -> Option<&'static str> {
            match (r.class, r.num, r.size) {
                $((RegClass::$class, $num, $size) => Some($name),)+
                _ => None,
            }
        }
    };
}

#[rustfmt::skip]
named_registers! {
    // 64-bit
    ("rax", Gpr, 0, 8, false), ("rcx", Gpr, 1, 8, false),
    ("rdx", Gpr, 2, 8, false), ("rbx", Gpr, 3, 8, false),
    ("rsp", Gpr, 4, 8, false), ("rbp", Gpr, 5, 8, false),
    ("rsi", Gpr, 6, 8, false), ("rdi", Gpr, 7, 8, false),
    // 32-bit
    ("eax", Gpr, 0, 4, false), ("ecx", Gpr, 1, 4, false),
    ("edx", Gpr, 2, 4, false), ("ebx", Gpr, 3, 4, false),
    ("esp", Gpr, 4, 4, false), ("ebp", Gpr, 5, 4, false),
    ("esi", Gpr, 6, 4, false), ("edi", Gpr, 7, 4, false),
    // 16-bit
    ("ax", Gpr, 0, 2, false), ("cx", Gpr, 1, 2, false),
    ("dx", Gpr, 2, 2, false), ("bx", Gpr, 3, 2, false),
    ("sp", Gpr, 4, 2, false), ("bp", Gpr, 5, 2, false),
    ("si", Gpr, 6, 2, false), ("di", Gpr, 7, 2, false),
    // Byte registers 4–7 name different registers with and without REX.
    ("al", Gpr, 0, 1, false), ("cl", Gpr, 1, 1, false),
    ("dl", Gpr, 2, 1, false), ("bl", Gpr, 3, 1, false),
    ("spl", Gpr, 4, 1, true), ("bpl", Gpr, 5, 1, true),
    ("sil", Gpr, 6, 1, true), ("dil", Gpr, 7, 1, true),
    ("ah", GprHigh, 4, 1, false), ("ch", GprHigh, 5, 1, false),
    ("dh", GprHigh, 6, 1, false), ("bh", GprHigh, 7, 1, false),
    // Segments
    ("es", Segment, 0, 2, false), ("cs", Segment, 1, 2, false),
    ("ss", Segment, 2, 2, false), ("ds", Segment, 3, 2, false),
    ("fs", Segment, 4, 2, false), ("gs", Segment, 5, 2, false),
    // Instruction pointer and x87 stack top.
    ("rip", Rip, 0, 8, false), ("eip", Rip, 0, 4, false),
    ("st", St, 0, 10, false),
}

/// Looks up a register by its lowercase name. Numbered families use
/// canonical decimal spelling, so e.g. `xmm01` remains a symbol.
pub fn lookup(name: &str) -> Option<Reg> {
    use RegClass::*;
    let (digits, class, size, count) = match name.as_bytes() {
        [b'r', rest @ ..] if rest.first().is_some_and(u8::is_ascii_digit) => {
            let (digits, size) = match rest {
                [digits @ .., b'b'] => (digits, 1),
                [digits @ .., b'w'] => (digits, 2),
                [digits @ .., b'd'] => (digits, 4),
                _ => (rest, 8),
            };
            (digits, Gpr, size, 32)
        }
        [b'm', b'm', n @ ..] => (n, Mmx, 8, 8),
        [b'x', b'm', b'm', n @ ..] => (n, Xmm, 16, 32),
        [b'y', b'm', b'm', n @ ..] => (n, Ymm, 32, 32),
        [b'z', b'm', b'm', n @ ..] => (n, Zmm, 64, 32),
        [b'k', n @ ..] => (n, Mask, 8, 8),
        [b'b', b'n', b'd', n @ ..] => (n, Bnd, 16, 4),
        [b't', b'm', b'm', n @ ..] => (n, Tmm, 0, 8),
        // The instruction and mode determine the width of these registers.
        [b'c', b'r', n @ ..] => (n, Control, 0, 16),
        [b'd', b'r' | b'b', n @ ..] => (n, Debug, 0, 16),
        [b't', b'r', n @ ..] => (n, Test, 0, 8),
        _ => return named(name),
    };
    let num = match digits {
        [d @ b'0'..=b'9'] => d - b'0',
        [a @ b'1'..=b'3', b @ b'0'..=b'9'] => (a - b'0') * 10 + (b - b'0'),
        _ => return None,
    };
    (num < count && (class != Gpr || num >= 8)).then_some(Reg {
        class,
        num,
        size,
        rex_required: false,
    })
}

/// Outside `.allow_index_reg`, these are ordinary symbol names in Intel
/// syntax. Keep them out of unconditional register lookup.
pub(super) fn no_index(name: &str, state: &crate::arch::ArchState) -> Option<Reg> {
    if state.features & super::ALLOW_INDEX_REG == 0 {
        return None;
    }
    let size = match name {
        "eiz" => 4,
        "riz" if state.bits == 64 => 8,
        _ => return None,
    };
    Some(Reg {
        class: RegClass::NoIndex,
        num: 4,
        size,
        rex_required: false,
    })
}

/// Looks up a register that exists in `bits`-bit mode. Outside 64-bit mode
/// the registers only REX, EVEX or long mode can reach are not registers at
/// all to GNU as: an unknown name in AT&T syntax, and an ordinary symbol in
/// Intel syntax.
pub fn lookup_in_mode(name: &str, bits: u8) -> Option<Reg> {
    lookup(name).filter(|r| {
        if bits == 64 {
            r.class != RegClass::Test
        } else {
            !r.only_64()
        }
    })
}

impl Reg {
    /// True for a register that only exists in 64-bit mode.
    pub fn only_64(&self) -> bool {
        match self.class {
            RegClass::Gpr => self.size == 8 || self.num >= 8 || self.rex_required,
            RegClass::Rip => self.size == 8,
            RegClass::Xmm | RegClass::Ymm | RegClass::Zmm | RegClass::Control | RegClass::Debug => {
                self.num >= 8
            }
            _ => false,
        }
    }
}

/// `st(n)`: the x87 stack register `n` places from the top.
pub fn st(n: u8) -> Option<Reg> {
    (n < 8).then_some(Reg {
        class: RegClass::St,
        num: n,
        size: 10,
        rex_required: false,
    })
}

/// The canonical name of a register, for diagnostics.
pub fn name_of(r: Reg) -> Cow<'static, str> {
    use RegClass::*;
    if let Some(name) = named_spelling(r) {
        return Cow::Borrowed(name);
    }
    let n = r.num;
    let stem = match r.class {
        NoIndex => return Cow::Borrowed(if r.size == 8 { "riz" } else { "eiz" }),
        St => return Cow::Owned(format!("st({n})")),
        Gpr if (8..32).contains(&n) => {
            let suffix = match r.size {
                1 => "b",
                2 => "w",
                4 => "d",
                8 => "",
                _ => return Cow::Borrowed("?"),
            };
            return Cow::Owned(format!("r{n}{suffix}"));
        }
        Mmx => "mm",
        Xmm => "xmm",
        Ymm => "ymm",
        Zmm => "zmm",
        Mask => "k",
        Bnd => "bnd",
        Tmm => "tmm",
        Control => "cr",
        Debug => "dr",
        Test => "tr",
        _ => return Cow::Borrowed("?"),
    };
    Cow::Owned(format!("{stem}{n}"))
}

/// True if `name` is a register in this architecture.
#[allow(dead_code)]
pub fn is_register(name: &str) -> bool {
    lookup(name).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_by_size() {
        assert_eq!(
            lookup("rax").unwrap(),
            Reg {
                class: RegClass::Gpr,
                num: 0,
                size: 8,
                rex_required: false
            }
        );
        assert_eq!(lookup("eax").unwrap().size, 4);
        assert_eq!(lookup("ax").unwrap().size, 2);
        assert_eq!(lookup("al").unwrap().size, 1);
        assert_eq!(lookup("r15b").unwrap().num, 15);
    }

    #[test]
    fn high_byte_registers_are_distinct() {
        let ah = lookup("ah").unwrap();
        assert_eq!(ah.class, RegClass::GprHigh);
        assert_eq!(ah.num, 4);
        // spl shares ah's number but is a normal GPR needing REX.
        let spl = lookup("spl").unwrap();
        assert_eq!(spl.class, RegClass::Gpr);
        assert_eq!(spl.num, 4);
        assert!(spl.rex_required);
    }

    #[test]
    fn rsp_cannot_be_an_index() {
        assert!(!lookup("rsp").unwrap().valid_index());
        assert!(lookup("rbp").unwrap().valid_index());
        assert!(lookup("r12").unwrap().valid_index());
    }

    #[test]
    fn names_round_trip() {
        for n in [
            "rax", "r13d", "sil", "ah", "xmm7", "gs", "mm3", "k5", "ymm12", "zmm31",
        ] {
            assert_eq!(name_of(lookup(n).unwrap()), n);
        }
    }

    #[test]
    fn numbered_registers_require_canonical_spelling_and_range() {
        use RegClass::*;
        for (stem, class, size, count) in [
            ("mm", Mmx, 8, 8),
            ("xmm", Xmm, 16, 32),
            ("ymm", Ymm, 32, 32),
            ("zmm", Zmm, 64, 32),
            ("k", Mask, 8, 8),
            ("bnd", Bnd, 16, 4),
            ("tmm", Tmm, 0, 8),
            ("cr", Control, 0, 16),
            ("dr", Debug, 0, 16),
            ("tr", Test, 0, 8),
        ] {
            for n in 0..count {
                let name = format!("{stem}{n}");
                let r = lookup(&name).unwrap();
                assert_eq!((r.class, r.num, r.size), (class, n, size), "{name}");
                assert_eq!(name_of(r), name);
                if class == Debug {
                    assert_eq!(lookup(&format!("db{n}")), Some(r));
                }
            }
            for name in [
                format!("{stem}{count}"),
                format!("{stem}01"),
                format!("{stem}+1"),
            ] {
                assert!(lookup(&name).is_none(), "{name}");
            }
        }
        for (suffix, size) in [("", 8), ("d", 4), ("w", 2), ("b", 1)] {
            for n in 8..32 {
                let name = format!("r{n}{suffix}");
                let r = lookup(&name).unwrap();
                assert_eq!((r.class, r.num, r.size), (Gpr, n, size), "{name}");
                assert_eq!(name_of(r), name);
            }
        }
        for name in ["r7", "r7d", "r08", "r32w", "r8d0", "xmm1é", "db16", "st0"] {
            assert!(lookup(name).is_none(), "{name}");
        }
    }

    #[test]
    fn apx_registers_exist_in_every_width() {
        for (name, size) in [("r16", 8u8), ("r23d", 4), ("r28w", 2), ("r31b", 1)] {
            let r = lookup(name).unwrap();
            assert_eq!(r.class, RegClass::Gpr);
            assert_eq!(r.size, size);
            assert!(r.needs_rex2(), "`{name}` needs REX2");
            assert!(r.only_64());
            assert_eq!(name_of(r), name);
        }
        assert_eq!(lookup("r16").unwrap().num, 16);
        assert_eq!(lookup("r31b").unwrap().num, 31);
        assert!(lookup("r32").is_none());
        assert!(lookup("r16l").is_none());
        assert!(!lookup("r15").unwrap().needs_rex2());
        // `r20` is a legal SIB index: only `rsp`'s number is reserved there,
        // and the fourth bit tells the two apart.
        assert!(lookup("r20").unwrap().valid_index());
        assert!(lookup_in_mode("r16", 32).is_none());
    }

    #[test]
    fn vector_classes_are_distinct_but_share_numbers() {
        assert_eq!(lookup("xmm31").unwrap().num, 31);
        assert_eq!(lookup("ymm31").unwrap().class, RegClass::Ymm);
        assert_eq!(lookup("zmm0").unwrap().size, 64);
        assert!(lookup("zmm16").unwrap().needs_evex_ext());
        assert!(!lookup("zmm15").unwrap().needs_evex_ext());
        assert!(lookup("xmm32").is_none());
        assert!(lookup("k8").is_none());
        assert!(lookup("mm8").is_none());
    }
}
