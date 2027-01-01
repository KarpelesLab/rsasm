//! Output writers.

pub mod coff;
pub mod elf;
pub mod ihex;
pub mod macho;
pub mod o65;
pub mod omf;
pub mod raw;
pub(crate) mod retro;
pub mod vobj;

fn push_hex(out: &mut Vec<u8>, byte: u8) {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    out.extend_from_slice(&[
        DIGITS[usize::from(byte >> 4)],
        DIGITS[usize::from(byte & 15)],
    ]);
}

/// The address-significance table is a sequence of ULEB128 symbol indices.
/// An explicit empty table is meaningful, so its presence is separate from
/// the list of symbols. An entry alone does not force a symbol into the object.
#[derive(Default)]
pub(crate) struct AddrSig {
    pub(crate) emit: bool,
    pub(crate) symbols: Vec<crate::symbol::SymbolId>,
}

impl AddrSig {
    fn bytes(&self, index_of: impl Fn(crate::symbol::SymbolId) -> Option<u32>) -> Vec<u8> {
        let mut bytes = Vec::new();
        for id in &self.symbols {
            if let Some(index) = index_of(*id) {
                crate::dwarf::push_uleb(&mut bytes, u64::from(index));
            }
        }
        bytes
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Format {
    /// ELF relocatable object.
    Elf,
    /// PE/COFF relocatable object, for Windows.
    Coff,
    /// Mach-O relocatable object (`MH_OBJECT`).
    MachO,
    /// Portable vasm relocatable object for retro processors.
    Vobj,
    /// o65 relocatable object for the 6502 family.
    O65,
    /// Intel/Microsoft 16-bit or 32-bit relocatable object.
    Omf,
    /// A flat image of the allocatable sections, with no metadata.
    Binary,
    /// The flat image as Intel HEX records; see [`ihex`].
    IntelHex,
}

impl Format {
    /// Whether the output is an image the assembler lays out itself, with
    /// every address final and nothing left to a linker.
    pub fn is_flat(self) -> bool {
        matches!(self, Format::Binary | Format::IntelHex)
    }

    pub fn from_name(s: &str) -> Option<Format> {
        Some(match s {
            "elf" | "elf32" | "elf64" | "elfx32" | "o" | "obj" => Format::Elf,
            // `win64` and `win32` are NASM's names for a COFF object, and
            // name the machine as well; see `main`.
            "coff" | "pe" | "win" | "win64" | "win32" => Format::Coff,
            "macho" | "macho64" | "mach-o" => Format::MachO,
            "vobj" => Format::Vobj,
            "o65" => Format::O65,
            "omf" | "omf16" | "omf32" => Format::Omf,
            "bin" | "binary" | "raw" => Format::Binary,
            "ihex" | "hex" | "intel-hex" => Format::IntelHex,
            _ => return None,
        })
    }

    /// Whether the format keeps relocation addends in the bytes they
    /// relocate and names its sections and symbols COFF's way.
    pub(crate) fn is_coff(self) -> bool {
        self == Format::Coff
    }

    /// The format a target name asks for: Darwin's triples
    /// (`x86_64-apple-macos`, `arm64-apple-ios`, `*-darwin*`) name Mach-O,
    /// Windows's (`x86_64-pc-windows-msvc`, `*-w64-mingw32`) PE/COFF, and
    /// everything else ELF.
    pub fn for_target(name: &str) -> Format {
        let name = name.to_ascii_lowercase();
        if name.contains("apple") || name.contains("darwin") || name.contains("macos") {
            Format::MachO
        } else if name.contains("windows") || name.contains("mingw") || name.contains("cygwin") {
            Format::Coff
        } else {
            Format::Elf
        }
    }
}

/// Alternative load images produced by linking ELF objects in memory.
/// The assembler uses [`Format::Elf`] for the intermediate object.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum LinkImage {
    /// Loadable contents in address order, with zero-filled gaps.
    Binary,
    /// Intel HEX records with load addresses.
    IntelHex,
    /// Motorola S-records with load addresses.
    SRecord,
    /// An AmigaDOS load file for m68k.
    AmigaHunk,
}

impl LinkImage {
    /// Parse a name accepted by `--oformat`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "srec" | "srecord" => Some(Self::SRecord),
            "amigahunk" | "hunk" => Some(Self::AmigaHunk),
            _ => match Format::from_name(name)? {
                Format::Binary => Some(Self::Binary),
                Format::IntelHex => Some(Self::IntelHex),
                _ => None,
            },
        }
    }
}

#[derive(Debug)]
#[non_exhaustive]
pub enum OutputError {
    Unsupported(String),
    Io(std::io::Error),
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutputError::Unsupported(m) => write!(f, "{m}"),
            OutputError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for OutputError {}

impl From<std::io::Error> for OutputError {
    fn from(e: std::io::Error) -> OutputError {
        OutputError::Io(e)
    }
}
