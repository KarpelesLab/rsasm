//! ELF relocation types for i386, x86-64 and x32.
//!
//! Two independent things decide a relocation, and they are easy to conflate:
//!
//! - **The numbering follows the object.** i386 and x86-64 number their
//!   relocations differently, and a `.code32` stretch inside an x86-64 object
//!   still uses `R_X86_64_*`. The x32 ABI uses the x86-64 table in ELF32.
//! - **Some choices follow the mode.** A plain `call` gets `PLT32` in 64-bit
//!   mode but `PC32` in 32-bit mode — even inside an x86-64 object — so those
//!   decisions look at the current `bits` instead.
//!
//! Both were checked against GNU as. The numbering agrees between the ABIs
//! only by coincidence for `PC32` (2) and `PLT32` (4); the absolute sizes
//! differ, which is why using one table for both produced i386 objects that a
//! linker could not make sense of.

/// Which psABI's relocation numbering an object uses.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Abi {
    I386,
    X86_64,
}

/// GNU as permits 64-bit absolute values and symbol sizes in x32, but
/// the large-model GOT, TLS and PC-relative operations require ELF64.
/// Check the final relocation after folding local labels and offsets.
pub(crate) fn check_x32(kind: u32, size: u8, addend: i64) -> Result<(), String> {
    use x86_64::*;
    if matches!(
        kind,
        DTPOFF64 | TPOFF64 | PC64 | GOTOFF64 | GOT64 | GOTPCREL64 | GOTPC64 | GOTPLT64 | PLTOFF64
    ) {
        return Err(format!(
            "cannot represent x86-64 relocation {kind} in x32 mode"
        ));
    }
    // ELF32 RELA stores a signed 32-bit addend. For narrower fields GAS
    // also permits an unsigned spelling and checks the magnitude.
    let fits = match size {
        1 | 2 | 4 => addend.unsigned_abs() < 1u64 << (size * 8),
        _ => i32::try_from(addend).is_ok(),
    };
    if !fits {
        return Err(format!(
            "addend {addend} does not fit in an x32 relocation for a {size}-byte field"
        ));
    }
    Ok(())
}

mod x86_64 {
    pub const ABS64: u32 = 1;
    pub const PC32: u32 = 2;
    pub const GOT32: u32 = 3;
    pub const PLT32: u32 = 4;
    pub const GOTPCREL: u32 = 9;
    pub const ABS32: u32 = 10;
    pub const ABS32S: u32 = 11;
    pub const ABS16: u32 = 12;
    pub const PC16: u32 = 13;
    pub const ABS8: u32 = 14;
    pub const PC8: u32 = 15;
    pub const GOTOFF64: u32 = 25;
    pub const GOTPC32: u32 = 26;
    pub const GOT64: u32 = 27;
    pub const PC64: u32 = 24;
    pub const GOTPCREL64: u32 = 28;
    pub const GOTPC64: u32 = 29;
    pub const GOTPLT64: u32 = 30;
    pub const PLTOFF64: u32 = 31;
    pub const GOTPCRELX: u32 = 41;
    pub const REX_GOTPCRELX: u32 = 42;
    pub const CODE_4_GOTPCRELX: u32 = 43;
    pub const CODE_4_GOTTPOFF: u32 = 44;
    pub const CODE_4_GOTPC32_TLSDESC: u32 = 45;
    pub const CODE_6_GOTPCRELX: u32 = 49;
    pub const CODE_6_GOTTPOFF: u32 = 50;
    pub const DTPOFF64: u32 = 17;
    pub const TPOFF64: u32 = 18;
    pub const TLSGD: u32 = 19;
    pub const TLSLD: u32 = 20;
    pub const DTPOFF32: u32 = 21;
    pub const GOTTPOFF: u32 = 22;
    pub const TPOFF32: u32 = 23;
    pub const GOTPC32_TLSDESC: u32 = 34;
    pub const TLSDESC_CALL: u32 = 35;
    pub const SIZE32: u32 = 32;
    pub const SIZE64: u32 = 33;
}

mod i386 {
    pub const ABS32: u32 = 1;
    pub const PC32: u32 = 2;
    pub const GOT32: u32 = 3;
    pub const PLT32: u32 = 4;
    pub const GOTOFF: u32 = 9;
    pub const GOTPC: u32 = 10;
    pub const TLS_IE: u32 = 15;
    pub const TLS_GOTIE: u32 = 16;
    pub const TLS_LE: u32 = 17;
    pub const TLS_GD: u32 = 18;
    pub const TLS_LDM: u32 = 19;
    pub const ABS16: u32 = 20;
    pub const PC16: u32 = 21;
    pub const ABS8: u32 = 22;
    pub const PC8: u32 = 23;
    pub const TLS_LDO_32: u32 = 32;
    pub const TLS_IE_32: u32 = 33;
    pub const TLS_LE_32: u32 = 34;
    pub const SIZE32: u32 = 38;
    pub const TLS_GOTDESC: u32 = 39;
    pub const TLS_DESC_CALL: u32 = 40;
    pub const GOT32X: u32 = 43;
}

impl Abi {
    /// The ABI of an object whose default mode is `bits` — the same thing
    /// `elf_machine` keys on, so the two can never disagree.
    pub fn for_object_bits(bits: u8) -> Abi {
        if bits == 64 { Abi::X86_64 } else { Abi::I386 }
    }

    /// The absolute relocation for an `n`-byte field.
    pub fn abs(self, n: u8) -> Option<u32> {
        Some(match (self, n) {
            (Abi::X86_64, 1) => x86_64::ABS8,
            (Abi::X86_64, 2) => x86_64::ABS16,
            (Abi::X86_64, 4) => x86_64::ABS32,
            (Abi::X86_64, 8) => x86_64::ABS64,
            (Abi::I386, 1) => i386::ABS8,
            (Abi::I386, 2) => i386::ABS16,
            (Abi::I386, 4) => i386::ABS32,
            // i386 has no 64-bit relocation; a `.quad` of a symbol there is an
            // error rather than something to approximate.
            _ => return None,
        })
    }

    /// The PC-relative relocation for an `n`-byte field.
    pub fn pcrel(self, n: u8) -> Option<u32> {
        Some(match (self, n) {
            (Abi::X86_64, 1) => x86_64::PC8,
            (Abi::X86_64, 2) => x86_64::PC16,
            (Abi::X86_64, 4) => x86_64::PC32,
            (Abi::X86_64, 8) => x86_64::PC64,
            (Abi::I386, 1) => i386::PC8,
            (Abi::I386, 2) => i386::PC16,
            (Abi::I386, 4) => i386::PC32,
            _ => return None,
        })
    }

    /// A 32-bit field the CPU sign-extends to 64 bits, as a 64-bit-mode
    /// displacement or `mov $sym, %rax` immediate is. Only x86-64 has a
    /// distinct relocation for it; i386 has nothing to sign-extend into.
    pub fn abs32_signed(self) -> u32 {
        match self {
            Abi::X86_64 => x86_64::ABS32S,
            Abi::I386 => i386::ABS32,
        }
    }

    pub fn plt32(self) -> u32 {
        match self {
            Abi::X86_64 => x86_64::PLT32,
            Abi::I386 => i386::PLT32,
        }
    }

    /// `reloc`, with `PLT32` turned into `PC32`: what GNU as writes for a
    /// PC-relative reference to a local label, which has no PLT entry.
    pub fn plt_as_pc32(self, reloc: u32) -> u32 {
        if reloc == self.plt32() {
            self.pcrel(4).expect("both ABIs have PC32")
        } else {
            reloc
        }
    }

    #[allow(dead_code)]
    pub fn got32(self) -> u32 {
        match self {
            Abi::X86_64 => x86_64::GOT32,
            Abi::I386 => i386::GOT32,
        }
    }

    /// `@SIZE`: the size of the symbol rather than its address. x86-64 has a
    /// number for a four-byte field and one for an eight-byte field, i386
    /// only the four-byte one, and neither psABI has a smaller one, which is
    /// why GNU as refuses `.byte foo@SIZE` and a 16-bit immediate.
    pub fn size(self, n: u8) -> Option<u32> {
        Some(match (self, n) {
            (Abi::X86_64, 4) => x86_64::SIZE32,
            (Abi::X86_64, 8) => x86_64::SIZE64,
            (Abi::I386, 4) => i386::SIZE32,
            _ => return None,
        })
    }

    /// True for `R_X86_64_32S`, the relocation a 32-bit field the CPU
    /// sign-extends asks for. `@SIZE` has no signed form, and GNU as refuses
    /// the pair — "relocated field and relocation type differ in signedness"
    /// — rather than range-check a size as if it could be negative.
    pub fn is_abs32_signed(self, reloc: u32) -> bool {
        self == Abi::X86_64 && reloc == x86_64::ABS32S
    }

    /// The relocation an i386 `@` modifier names for a 32-bit field, where
    /// every one of them is: `@GOTOFF` and the TLS models. `@PLT`, `@GOT`
    /// and `@SIZE` are shared with x86-64 and handled by their own methods.
    pub fn i386_modifier(name: &str) -> Option<u32> {
        Some(match name {
            "plt" => i386::PLT32,
            "got" => i386::GOT32,
            "gotoff" => i386::GOTOFF,
            "tlsgd" => i386::TLS_GD,
            "tlsldm" => i386::TLS_LDM,
            "dtpoff" => i386::TLS_LDO_32,
            "ntpoff" => i386::TLS_LE,
            "tpoff" => i386::TLS_LE_32,
            "gotntpoff" => i386::TLS_GOTIE,
            "indntpoff" | "tlsie" => i386::TLS_IE,
            "gottpoff" => i386::TLS_IE_32,
            "tlsdesc" => i386::TLS_GOTDESC,
            _ => return None,
        })
    }

    /// The relocation an x86-64 TLS `@` modifier names. Only `@DTPOFF` and
    /// `@TPOFF` have a 64-bit form, which GNU as substitutes for the 32-bit
    /// one in an eight-byte field; the rest are 32-bit only, so `.quad
    /// foo@TLSGD` is an error there rather than something to widen. The four
    /// modifiers with no x86-64 relocation at all — `@TLSLDM`, `@NTPOFF`,
    /// `@GOTNTPOFF` and `@INDNTPOFF` — are i386's alone.
    pub fn x86_64_tls_modifier(name: &str, size: u8) -> Option<u32> {
        Some(match (name, size) {
            ("tlsgd", 4) => x86_64::TLSGD,
            ("tlsld", 4) => x86_64::TLSLD,
            ("gottpoff", 4) => x86_64::GOTTPOFF,
            ("tlsdesc", 4) => x86_64::GOTPC32_TLSDESC,
            ("dtpoff", 4) => x86_64::DTPOFF32,
            ("dtpoff", 8) => x86_64::DTPOFF64,
            ("tpoff", 4) => x86_64::TPOFF32,
            ("tpoff", 8) => x86_64::TPOFF64,
            _ => return None,
        })
    }

    /// `@TLSCALL`, whose relocation covers no bytes at all: it marks the
    /// `call` through the TLS descriptor so that a linker resolving the
    /// variable locally can rewrite the whole sequence. GNU as puts it on the
    /// first byte of the instruction, which is why the fixup carrying it is
    /// zero bytes wide.
    pub fn tlsdesc_call(self) -> u32 {
        match self {
            Abi::X86_64 => x86_64::TLSDESC_CALL,
            Abi::I386 => i386::TLS_DESC_CALL,
        }
    }

    /// `R_386_GOT32X`: a `@GOT` load the linker may turn into a direct one
    /// when the symbol resolves locally.
    pub const I386_GOT32X: u32 = i386::GOT32X;

    /// `@GOTPCREL` is RIP-relative, so it only exists on x86-64. An eight-byte
    /// field takes the 64-bit number, as GNU as writes `.quad foo@GOTPCREL`.
    pub fn gotpcrel(self, size: u8) -> Option<u32> {
        match (self, size) {
            (Abi::X86_64, 8) => Some(x86_64::GOTPCREL64),
            (Abi::X86_64, 4) => Some(x86_64::GOTPCREL),
            _ => None,
        }
    }

    /// `R_X86_64_GOTPCRELX` and `R_X86_64_REX_GOTPCRELX`: the same GOT load
    /// on one of the instruction forms the linker may rewrite into a direct
    /// reference, with the two numbers distinguished by whether the
    /// instruction carries a REX prefix — the linker needs to know, since the
    /// form it rewrites to keeps it.
    pub const X86_64_GOTPCRELX: u32 = x86_64::GOTPCRELX;
    pub const X86_64_REX_GOTPCRELX: u32 = x86_64::REX_GOTPCRELX;

    /// The linker uses the relocation to locate and rewrite the prefix,
    /// opcode and ModRM before the displacement. REX2 takes two bytes and
    /// APX extended EVEX four, giving CODE_4 and CODE_6 respectively.
    pub(super) fn relaxable_x86_64(name: &str, prefix_len: u8) -> Option<u32> {
        Some(match (name, prefix_len) {
            ("gotpcrel", 0) => Self::X86_64_GOTPCRELX,
            ("gotpcrel", 1) => Self::X86_64_REX_GOTPCRELX,
            ("gotpcrel", 2) => x86_64::CODE_4_GOTPCRELX,
            ("gotpcrel", 4) => x86_64::CODE_6_GOTPCRELX,
            ("gottpoff", 2) => x86_64::CODE_4_GOTTPOFF,
            ("gottpoff", 4) => x86_64::CODE_6_GOTTPOFF,
            ("tlsdesc", 2) => x86_64::CODE_4_GOTPC32_TLSDESC,
            _ => return None,
        })
    }

    /// True for a relaxable `@GOTPCREL` relocation.
    pub fn is_gotpcrelx(reloc: u32) -> bool {
        matches!(
            reloc,
            x86_64::GOTPCRELX
                | x86_64::REX_GOTPCRELX
                | x86_64::CODE_4_GOTPCRELX
                | x86_64::CODE_6_GOTPCRELX
        )
    }

    /// These instruction-specific relocations override the generic number
    /// the same modifier would select in a data directive.
    pub(super) fn is_relaxable_x86_64(name: &str, reloc: u32) -> bool {
        match name {
            "gotpcrel" => Self::is_gotpcrelx(reloc),
            "gottpoff" => matches!(reloc, x86_64::CODE_4_GOTTPOFF | x86_64::CODE_6_GOTTPOFF),
            "tlsdesc" => reloc == x86_64::CODE_4_GOTPC32_TLSDESC,
            _ => false,
        }
    }

    /// The relocation NASM's `wrt ..got` selects: the address of the symbol's
    /// GOT slot as a 64-bit value (`GOT64`), its 32-bit form on i386
    /// (`GOT32`), or, on a RIP-relative field, the PC-relative `GOTPCREL`.
    pub fn got(self, size: u8, pcrel: bool) -> Option<u32> {
        match (self, pcrel, size) {
            (Abi::X86_64, true, _) => Some(x86_64::GOTPCREL),
            (Abi::X86_64, false, 8) => Some(x86_64::GOT64),
            (Abi::X86_64, false, 4) => Some(x86_64::GOT32),
            (Abi::I386, false, 4) => Some(i386::GOT32),
            _ => None,
        }
    }

    /// `wrt ..gotoff`, the offset of the symbol from the GOT base: 64-bit on
    /// x86-64, 32-bit on i386.
    pub fn gotoff(self, size: u8) -> Option<u32> {
        match (self, size) {
            (Abi::X86_64, 8) => Some(x86_64::GOTOFF64),
            (Abi::I386, 4) => Some(i386::GOTOFF),
            _ => None,
        }
    }

    /// AMD64 psABI Table 4.10. GNU as still accepts the older GOTPLT64
    /// relocation, now marked deprecated in that table.
    pub(super) fn large_model(name: &str, size: u8) -> Option<u32> {
        match (name, size) {
            ("gotplt", 8) => Some(x86_64::GOTPLT64),
            ("pltoff", 8) => Some(x86_64::PLTOFF64),
            _ => None,
        }
    }

    /// A reference to the GOT base itself. Bare data references and
    /// differences against local labels both measure from the field.
    pub(super) fn got_base(self, reloc: u32) -> u32 {
        match (self, reloc) {
            (Abi::I386, i386::ABS32 | i386::PC32) => i386::GOTPC,
            (Abi::X86_64, x86_64::ABS32 | x86_64::ABS32S | x86_64::PC32) => x86_64::GOTPC32,
            (Abi::X86_64, x86_64::ABS64 | x86_64::PC64) => x86_64::GOTPC64,
            _ => reloc,
        }
    }

    /// The distance from the field to the GOT base.
    pub fn gotpc(self, size: u8) -> Option<u32> {
        match (self, size) {
            (Abi::X86_64, 4) => Some(x86_64::GOTPC32),
            (Abi::X86_64, 8) => Some(x86_64::GOTPC64),
            (Abi::I386, 4) => Some(i386::GOTPC),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_abis_agree_only_where_the_psabis_do() {
        // Coincidence, not design: these two share a number.
        assert_eq!(Abi::I386.pcrel(4), Abi::X86_64.pcrel(4));
        assert_eq!(Abi::I386.plt32(), Abi::X86_64.plt32());
        // And this is the difference that broke i386 objects.
        assert_eq!(Abi::I386.abs(4), Some(1));
        assert_eq!(Abi::X86_64.abs(4), Some(10));
    }

    #[test]
    fn i386_has_no_64_bit_or_rip_relative_relocations() {
        assert_eq!(Abi::I386.abs(8), None);
        assert_eq!(Abi::I386.pcrel(8), None);
        assert_eq!(Abi::I386.gotpcrel(4), None);
    }
}
