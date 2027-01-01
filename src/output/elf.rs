//! ELF relocatable object output, 32- and 64-bit.
//!
//! Only `ET_REL` is produced: rsasm is an assembler, so linking is somebody
//! else's job.
//!
//! The class follows the target ABI (see [`class_bytes`]) and changes more than the
//! field widths: `Elf32_Sym` orders its members differently from `Elf64_Sym`,
//! and `r_info` packs the symbol index into 24 bits rather than 32. The
//! relocation *format* also varies by architecture rather than by class —
//! see [`uses_rela`].

use super::OutputError;
use crate::assembler::Assembler;
use crate::section::{SectionId, SectionKind};
use crate::symbol::{Binding, SymType, SymbolId, SymbolValue, Visibility};
use std::borrow::Cow;
use std::collections::HashMap;

const EI_NIDENT: usize = 16;
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ELFDATA2MSB: u8 = 2;
const EV_CURRENT: u8 = 1;
const ET_REL: u16 = 1;

const SHT_NULL: u32 = 0;
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_RELA: u32 = 4;
const SHT_REL: u32 = 9;
const SHT_NOBITS: u32 = 8;
const SHT_NOTE: u32 = 7;
const SHT_INIT_ARRAY: u32 = 14;
const SHT_FINI_ARRAY: u32 = 15;
const SHT_PREINIT_ARRAY: u32 = 16;
const SHT_GROUP: u32 = 17;
const SHT_SYMTAB_SHNDX: u32 = 18;
const GRP_COMDAT: u32 = 1;
const SHT_LLVM_ADDRSIG: u32 = 0x6fff_4c03;
const SHT_MIPS_DWARF: u32 = 0x7000_001e;
const EM_MIPS: u16 = 8;

pub(crate) const SHF_WRITE: u64 = 0x1;
pub(crate) const SHF_ALLOC: u64 = 0x2;
pub(crate) const SHF_EXECINSTR: u64 = 0x4;
pub(crate) const SHF_MERGE: u64 = 0x10;
pub(crate) const SHF_STRINGS: u64 = 0x20;
const SHF_INFO_LINK: u64 = 0x40;
pub(crate) const SHF_LINK_ORDER: u64 = 0x80;
pub(crate) const SHF_GROUP: u64 = 0x200;
pub(crate) const SHF_TLS: u64 = 0x400;
#[cfg(feature = "compression")]
const SHF_COMPRESSED: u64 = 0x800;
pub(crate) const SHF_GNU_RETAIN: u64 = 1 << 21;
pub(crate) const SHF_GNU_MBIND: u64 = 1 << 24;
pub(crate) const SHF_X86_64_LARGE: u64 = 1 << 28;
pub(crate) const SHF_EXCLUDE: u64 = 0x8000_0000;

const SHN_UNDEF: u32 = 0;
const SHN_LORESERVE: u32 = 0xff00;
pub(crate) const SHN_X86_64_LCOMMON: u16 = 0xff02;
const SHN_ABS: u16 = 0xfff1;
const SHN_COMMON: u16 = 0xfff2;
const SHN_XINDEX: u16 = 0xffff;

const STB_LOCAL: u8 = 0;
const STB_GLOBAL: u8 = 1;
const STB_WEAK: u8 = 2;
const STB_GNU_UNIQUE: u8 = 10;

const STT_NOTYPE: u8 = 0;
const STT_OBJECT: u8 = 1;
const STT_FUNC: u8 = 2;
const STT_SECTION: u8 = 3;
const STT_FILE: u8 = 4;
const STT_COMMON: u8 = 5;
const STT_TLS: u8 = 6;
const STT_GNU_IFUNC: u8 = 10;

/// Give numeric type names the same layout rules as their named forms.
pub(crate) fn numeric_kind(ty: u32) -> SectionKind {
    match ty {
        SHT_NOBITS => SectionKind::Nobits,
        SHT_NOTE => SectionKind::Note,
        SHT_INIT_ARRAY => SectionKind::InitArray,
        SHT_FINI_ARRAY => SectionKind::FiniArray,
        SHT_PREINIT_ARRAY => SectionKind::PreinitArray,
        other => SectionKind::Elf(other),
    }
}

/// Which ELF class is being written. Everything whose width or layout differs
/// between the two goes through here rather than through a scattering of
/// `if is_64` tests.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Class {
    Elf32,
    Elf64,
}

impl Class {
    fn ehdr_size(self) -> u64 {
        match self {
            Class::Elf32 => 52,
            Class::Elf64 => 64,
        }
    }

    fn shdr_size(self) -> u64 {
        match self {
            Class::Elf32 => 40,
            Class::Elf64 => 64,
        }
    }

    fn sym_size(self) -> u64 {
        match self {
            Class::Elf32 => 16,
            Class::Elf64 => 24,
        }
    }

    fn rel_size(self, rela: bool) -> u64 {
        match (self, rela) {
            (Class::Elf32, false) => 8,
            (Class::Elf32, true) => 12,
            (Class::Elf64, false) => 16,
            (Class::Elf64, true) => 24,
        }
    }

    /// Alignment the tables want. 32-bit ELF only needs word alignment.
    fn table_align(self) -> u64 {
        match self {
            Class::Elf32 => 4,
            Class::Elf64 => 8,
        }
    }
}

/// Whether this machine's psABI carries relocation addends in the relocation
/// entry (`RELA`) or in the field being relocated (`REL`).
///
/// Mostly a property of the machine, not of the ELF class: i386 and ARM use
/// `REL` while PowerPC, SPARC, RISC-V, AArch64 and x86-64 use `RELA`. MIPS is
/// the exception. For n32 use `target_uses_rela` to distinguish it from o32.
/// Not API.
#[doc(hidden)]
pub fn uses_rela(machine: u16, elf64: bool) -> bool {
    match machine {
        3 | 40 | 53 | 70 => false, // EM_386, EM_ARM, EM_68HC12, EM_68HC11
        8 => elf64,                // EM_MIPS
        _ => true,
    }
}

/// MIPS o32 and n32 both use ELF32. The new ABIs (64-bit registers)
/// use RELA even when the pointers are 32 bits wide.
pub(crate) fn target_uses_rela(arch: &dyn crate::arch::Architecture) -> bool {
    uses_rela(arch.elf_machine(), is_elf64(arch))
        || (arch.elf_machine() == EM_MIPS && arch.initial_state().bits == 64)
}

/// Width of the ELF container, in bytes. The GNU ABIs for Z80, 68HC11,
/// 68HC12 and 16-bit i386 code use ELF32 with narrower memory addresses.
#[doc(hidden)]
pub fn class_bytes(arch: &dyn crate::arch::Architecture) -> u8 {
    match (
        arch.pointer_bytes(&arch.initial_state()),
        arch.elf_machine(),
    ) {
        (2, 3 | 53 | 70 | 220) => 4,
        (n, _) => n,
    }
}

/// Whether an object for `arch` is ELF64. The initial pointer width selects
/// the class, even when the target has wider registers (MIPS n32 and x32).
/// Not API.
#[doc(hidden)]
pub fn is_elf64(arch: &dyn crate::arch::Architecture) -> bool {
    arch.pointer_bytes(&arch.initial_state()) == 8
}

/// A growable string table with deduplication of whole strings.
#[derive(Default)]
struct StrTab<'a> {
    bytes: Vec<u8>,
    seen: HashMap<Cow<'a, str>, u32>,
}

impl<'a> StrTab<'a> {
    fn new() -> Self {
        StrTab {
            bytes: vec![0],
            seen: HashMap::new(),
        }
    }

    // The interner owns almost all names for the duration of the write.
    // Only synthetic names, such as relocation sections, need storage.
    fn add(&mut self, s: impl Into<Cow<'a, str>>) -> u32 {
        let s = s.into();
        if s.is_empty() {
            return 0;
        }
        match self.seen.entry(s) {
            std::collections::hash_map::Entry::Occupied(o) => *o.get(),
            std::collections::hash_map::Entry::Vacant(v) => {
                let off = self.bytes.len() as u32;
                self.bytes.extend_from_slice(v.key().as_bytes());
                self.bytes.push(0);
                v.insert(off);
                off
            }
        }
    }
}

/// Little-endian byte sink. ELF is written in the target's byte order, which
/// for every architecture here is the same order as the data it describes.
struct Buf {
    out: Vec<u8>,
    big_endian: bool,
    class: Class,
}

impl Buf {
    fn u8(&mut self, v: u8) {
        self.out.push(v);
    }
    fn u16(&mut self, v: u16) {
        if self.big_endian {
            self.out.extend_from_slice(&v.to_be_bytes());
        } else {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn u32(&mut self, v: u32) {
        if self.big_endian {
            self.out.extend_from_slice(&v.to_be_bytes());
        } else {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn u64(&mut self, v: u64) {
        if self.big_endian {
            self.out.extend_from_slice(&v.to_be_bytes());
        } else {
            self.out.extend_from_slice(&v.to_le_bytes());
        }
    }
    /// An address, offset or size: 32 bits wide in ELF32, 64 in ELF64.
    fn addr(&mut self, v: u64) {
        match self.class {
            Class::Elf32 => self.u32(v as u32),
            Class::Elf64 => self.u64(v),
        }
    }

    fn saddr(&mut self, v: i64) {
        match self.class {
            Class::Elf32 => self.u32(v as u32),
            Class::Elf64 => self.u64(v as u64),
        }
    }
    fn pad_to(&mut self, align: u64) {
        while !(self.out.len() as u64).is_multiple_of(align) {
            self.out.push(0);
        }
    }
    fn len(&self) -> u64 {
        self.out.len() as u64
    }
}

/// One section header, filled in as the layout is decided.
#[derive(Default, Clone)]
struct Shdr {
    name: u32,
    ty: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    addralign: u64,
    entsize: u64,
}

/// The ELF header has two independent 16-bit fields. The section count
/// can reach SHN_LORESERVE while the last index is still one below it.
fn section_numbers(count: u32, names: u32, null: &mut Shdr) -> (u16, u16) {
    let shnum = if count >= SHN_LORESERVE {
        null.size = u64::from(count);
        0
    } else {
        count as u16
    };
    let shstrndx = if names >= SHN_LORESERVE {
        null.link = names;
        SHN_XINDEX
    } else {
        names as u16
    };
    (shnum, shstrndx)
}

fn section_index(headers: &[Shdr]) -> Result<u32, OutputError> {
    u32::try_from(headers.len())
        .map_err(|_| OutputError::Unsupported("too many ELF sections".into()))
}

/// Extended section indices do not extend ELF32's 24-bit relocation
/// symbol index. Composite n32 relocations emit the higher types later.
fn elf32_info(symbol: u32, kind: u32) -> Result<u32, OutputError> {
    if symbol > 0x00ff_ffff {
        return Err(OutputError::Unsupported(format!(
            "ELF32 relocation symbol index {symbol} exceeds 24 bits"
        )));
    }
    Ok((symbol << 8) | (kind & 0xff))
}

/// Compress the final bytes, leaving all symbols and relocation offsets
/// relative to the original section. The header records the original size
/// and alignment. Legacy GNU sections have a fixed big-endian size and
/// advertise their encoding through the section name instead of a flag.
#[cfg(feature = "compression")]
fn compress_debug_section(
    asm: &Assembler,
    sid: SectionId,
    name: &str,
    header: &mut Shdr,
    class: Class,
) -> Option<(String, Vec<u8>)> {
    use qld::debug::compress::deflate::Level;
    use qld::debug::section::{OutputCompression, compress_section};
    use qld::elf::read::format::{Elf32Be, Elf32Le, Elf64Be, Elf64Le};

    let mode = OutputCompression::from_option(asm.options.debug_compression.qld(), Level::DEFAULT)?;
    if !(name.starts_with(".debug_") || (mode.is_gabi() && name.starts_with(".gnu.linkonce.wi.")))
        || header.flags & (SHF_ALLOC | SHF_COMPRESSED) != 0
        || !matches!(header.ty, SHT_PROGBITS | SHT_MIPS_DWARF)
        || header.size <= 12
    {
        return None;
    }
    let encode = match (class, asm.target().endian() == crate::arch::Endian::Big) {
        (Class::Elf32, false) => compress_section::<Elf32Le>,
        (Class::Elf32, true) => compress_section::<Elf32Be>,
        (Class::Elf64, false) => compress_section::<Elf64Le>,
        (Class::Elf64, true) => compress_section::<Elf64Be>,
    };
    let bytes = encode(&asm.section_bytes(sid), mode, header.addralign);
    if bytes.len() as u64 >= header.size {
        return None;
    }
    header.size = bytes.len() as u64;
    let mut name = name.to_string();
    if mode.is_gabi() {
        header.flags |= SHF_COMPRESSED;
        header.addralign = class.table_align();
    } else {
        name.insert(1, 'z');
        header.addralign = 1;
    }
    Some((name, bytes))
}

/// An SHT_GROUP header precedes its member sections. The contents are a
/// flags word and a list of section indices, always 32-bit even in ELF64.
struct Group {
    index: u32,
    signature: SymbolId,
    comdat: bool,
    members: Vec<u32>,
}

/// A real section can occupy index 0xfff1 or 0xfff2. Preserve the
/// distinction from SHN_ABS and SHN_COMMON until the symbol is encoded.
#[derive(Clone, Copy)]
enum SymbolSection {
    Index(u32),
    Absolute,
    Common,
    LargeCommon,
}

impl SymbolSection {
    /// The symbol's st_shndx and its corresponding .symtab_shndx word.
    fn fields(self) -> (u16, u32) {
        match self {
            Self::Index(i) if i >= SHN_LORESERVE => (SHN_XINDEX, i),
            Self::Index(i) => (i as u16, 0),
            Self::Absolute => (SHN_ABS, 0),
            Self::Common => (SHN_COMMON, 0),
            Self::LargeCommon => (SHN_X86_64_LCOMMON, 0),
        }
    }
}

/// An assembler symbol that made it into the ELF symbol table.
struct OutSym {
    /// `None` for a mapping symbol, which no relocation names.
    id: Option<SymbolId>,
    name: u32,
    info: u8,
    other: u8,
    shndx: SymbolSection,
    value: u64,
    size: u64,
}

pub fn build(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    if !asm.options.relocatable {
        return Err(OutputError::Unsupported(
            "ELF output requires relocatable layout".into(),
        ));
    }
    // Only an explicit x32 target pairs EM_X86_64 with ELF32. A .code32
    // stretch in an ordinary x86-64 object leaves it ELF64, as does a
    // later .arch change.
    let class = match class_bytes(asm.target()) {
        8 => Class::Elf64,
        4 => Class::Elf32,
        n => {
            return Err(OutputError::Unsupported(format!(
                "ELF has no class for a {}-bit target; use `-f bin` instead",
                n as u32 * 8
            )));
        }
    };
    // A flat-image backend may still use 32-bit pointers. A matching
    // ELF class does not give it an ABI or a valid e_machine number.
    if asm.target().elf_machine() == 0 {
        return Err(OutputError::Unsupported(format!(
            "no ELF machine for `{}`. Use `-f bin` or `-f ihex`",
            asm.target().name()
        )));
    }
    if asm.diags.has_errors() {
        return Err(OutputError::Unsupported(
            "cannot write ELF after assembly errors".into(),
        ));
    }
    let rela = target_uses_rela(asm.target());
    let rel_size = class.rel_size(rela);

    let mut shstrtab = StrTab::new();
    let mut strtab = StrTab::new();

    // ---- decide which ELF sections exist ---------------------------------
    // Index 0 is the null header. Each group precedes its first member.
    // Relocations and the symbol and string tables follow the source sections.
    let mut shdrs: Vec<Shdr> = vec![Shdr {
        ty: SHT_NULL,
        ..Shdr::default()
    }];
    // Section ids are dense. No emitted section can have index SHN_UNDEF.
    let mut sec_index = vec![SHN_UNDEF; asm.sections.len()];
    let mut emitted: Vec<SectionId> = Vec::new();
    let mut compressed: HashMap<SectionId, (String, Vec<u8>)> = HashMap::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut group_index = HashMap::new();

    // The sections the target writes of its own accord keep the type and
    // flags their psABI gives them. See `Architecture::elf_attributes`.
    let attributes: HashMap<&'static str, (u32, u64)> = asm
        .attribute_sections()
        .iter()
        .map(|a| (a.name, (a.sh_type, a.sh_flags)))
        .collect();
    // A section with nothing in it but a label is written too, as both
    // references write it: the label needs a section to be in, and a
    // relocation against it one to name.
    let mut labelled = vec![false; asm.sections.len()];
    for (_, sym) in asm.symbols.iter() {
        if let SymbolValue::Label { section, .. } = sym.value {
            labelled[section.0 as usize] = true;
        }
    }
    for s in &asm.sections {
        let keep_empty = s.explicit || labelled[s.id.0 as usize];
        if s.size == 0 && s.frags.is_empty() && !keep_empty {
            continue;
        }
        if let Some(name) = s.group {
            let signature = asm
                .symbols
                .lookup(name)
                .ok_or_else(|| OutputError::Unsupported("missing ELF group signature".into()))?;
            let index = section_index(&shdrs)?;
            let i = *group_index.entry(name).or_insert_with(|| {
                shdrs.push(Shdr {
                    name: shstrtab.add(".group"),
                    ty: SHT_GROUP,
                    addralign: 4,
                    entsize: 4,
                    ..Shdr::default()
                });
                groups.push(Group {
                    index,
                    signature,
                    comdat: s.comdat,
                    members: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[i];
            if group.comdat != s.comdat {
                return Err(OutputError::Unsupported(format!(
                    "inconsistent COMDAT selection for group `{}`",
                    asm.interner.get(name)
                )));
            }
            group.members.push(section_index(&shdrs)?);
        }
        let idx = section_index(&shdrs)?;
        sec_index[s.id.0 as usize] = idx;
        emitted.push(s.id);
        let name = asm.interner.get(s.name);
        let mut header = Shdr {
            name: 0,
            ty: match s.kind {
                SectionKind::Nobits => SHT_NOBITS,
                SectionKind::Note => SHT_NOTE,
                SectionKind::InitArray => SHT_INIT_ARRAY,
                SectionKind::FiniArray => SHT_FINI_ARRAY,
                SectionKind::PreinitArray => SHT_PREINIT_ARRAY,
                SectionKind::Elf(ty) => ty,
                // MIPS gives DWARF sections a type of their own, in both GNU
                // as and llvm-mc.
                SectionKind::Progbits
                    if asm.target().elf_machine() == EM_MIPS && name.starts_with(".debug_") =>
                {
                    SHT_MIPS_DWARF
                }
                SectionKind::Progbits if attributes.contains_key(name) => attributes[name].0,
                SectionKind::Progbits => SHT_PROGBITS,
            },
            flags: match attributes.get(name) {
                Some(&(_, sh_flags)) => sh_flags,
                None => elf_flags(&s.flags) | s.elf_processor_flags,
            },
            addr: 0,
            offset: 0,
            size: s.size,
            link: s.elf_link,
            info: s.elf_info,
            addralign: s.align.max(1),
            entsize: s.entsize,
        };
        #[cfg(feature = "compression")]
        if let Some(payload) = compress_debug_section(asm, s.id, name, &mut header, class) {
            compressed.insert(s.id, payload);
        }
        header.name = match compressed.get(&s.id) {
            Some((compressed_name, _)) => shstrtab.add(compressed_name.clone()),
            None => shstrtab.add(name),
        };
        shdrs.push(header);
    }

    for &id in &emitted {
        if let Some(target) = asm.section(id).link_order {
            let header = &mut shdrs[sec_index[id.0 as usize] as usize];
            header.flags |= SHF_LINK_ORDER;
            let link = sec_index[target.0 as usize];
            if link == SHN_UNDEF {
                return Err(OutputError::Unsupported(
                    "missing linked ELF section".into(),
                ));
            }
            header.link = link;
        }
    }

    // ---- build the symbol table ------------------------------------------
    let (syms, first_global) = collect_symbols(asm, &sec_index, &mut strtab, &groups);
    // Symbol ids are dense. ELF index zero is reserved for STN_UNDEF,
    // so it doubles as the marker for a symbol omitted from the object.
    let mut sym_index = vec![0u32; asm.symbols.len()];
    for (i, sym) in syms.iter().enumerate() {
        if let Some(id) = sym.id {
            sym_index[id.0 as usize] = i as u32 + 1;
        }
    }

    // Relocation sections, one per section that needs them.
    let mut relocs_by_section = vec![Vec::new(); asm.sections.len()];
    for r in &asm.relocs {
        relocs_by_section[r.section.0 as usize].push(r);
    }
    let mut rela_for: Vec<(SectionId, u32)> = Vec::new();
    for &sid in &emitted {
        let list = &relocs_by_section[sid.0 as usize];
        if list.is_empty() {
            continue;
        }
        let target = sec_index[sid.0 as usize];
        let name = format!(
            "{}{}",
            if rela { ".rela" } else { ".rel" },
            compressed
                .get(&sid)
                .map_or_else(|| asm.interner.get(asm.section(sid).name), |p| &p.0)
        );
        let idx = section_index(&shdrs)?;
        rela_for.push((sid, idx));
        let mut flags = SHF_INFO_LINK;
        if let Some(name) = asm.section(sid).group {
            groups[group_index[&name]].members.push(idx);
            flags |= SHF_GROUP;
        }
        shdrs.push(Shdr {
            name: shstrtab.add(name),
            ty: if rela { SHT_RELA } else { SHT_REL },
            flags,
            addr: 0,
            offset: 0,
            size: 0, // Filled after emitting any composite n32 entries.
            // Patched below once the symtab index is known.
            link: 0,
            info: target,
            addralign: class.table_align(),
            entsize: rel_size,
        });
    }

    let addrsig = asm.addrsig.emit.then(|| {
        let idx = shdrs.len();
        shdrs.push(Shdr {
            name: shstrtab.add(".llvm_addrsig"),
            ty: SHT_LLVM_ADDRSIG,
            flags: SHF_EXCLUDE,
            addralign: 1,
            ..Shdr::default()
        });
        idx
    });
    let symtab_idx = section_index(&shdrs)?;
    shdrs.push(Shdr {
        name: shstrtab.add(".symtab"),
        ty: SHT_SYMTAB,
        flags: 0,
        addr: 0,
        offset: 0,
        size: (syms.len() as u64 + 1) * class.sym_size(),
        link: 0, // patched: .strtab
        info: first_global + 1,
        addralign: class.table_align(),
        entsize: class.sym_size(),
    });
    // One 32-bit word per symbol, including the null symbol. A large
    // object needs this table only if a symbol actually uses SHN_XINDEX.
    let symtab_shndx = (symtab_idx > SHN_LORESERVE && syms.iter().any(|s| s.shndx.fields().1 != 0))
        .then(|| {
            let idx = shdrs.len();
            shdrs.push(Shdr {
                name: shstrtab.add(".symtab_shndx"),
                ty: SHT_SYMTAB_SHNDX,
                size: (syms.len() as u64 + 1) * 4,
                link: symtab_idx,
                addralign: 4,
                entsize: 4,
                ..Shdr::default()
            });
            idx
        });
    let strtab_idx = section_index(&shdrs)?;
    shdrs.push(Shdr {
        name: shstrtab.add(".strtab"),
        ty: SHT_STRTAB,
        flags: 0,
        addr: 0,
        offset: 0,
        size: 0, // patched
        link: 0,
        info: 0,
        addralign: 1,
        entsize: 0,
    });
    let shstrtab_idx = section_index(&shdrs)?;
    shdrs.push(Shdr {
        name: shstrtab.add(".shstrtab"),
        ty: SHT_STRTAB,
        flags: 0,
        addr: 0,
        offset: 0,
        size: 0, // patched
        link: 0,
        info: 0,
        addralign: 1,
        entsize: 0,
    });

    let (shnum, shstrndx) = section_numbers(section_index(&shdrs)?, shstrtab_idx, &mut shdrs[0]);
    shdrs[symtab_idx as usize].link = strtab_idx;
    for (_, idx) in &rela_for {
        shdrs[*idx as usize].link = symtab_idx;
    }

    // ---- lay the file out -------------------------------------------------
    let big_endian = asm.target().endian() == crate::arch::Endian::Big;
    let mut buf = Buf {
        out: Vec::new(),
        big_endian,
        class,
    };
    buf.out.resize(class.ehdr_size() as usize, 0);

    for group in groups {
        let sh = &mut shdrs[group.index as usize];
        sh.link = symtab_idx;
        sh.info = sym_index[group.signature.0 as usize];
        buf.pad_to(4);
        sh.offset = buf.len();
        buf.u32(if group.comdat { GRP_COMDAT } else { 0 });
        for member in group.members {
            buf.u32(member);
        }
        sh.size = buf.len() - sh.offset;
    }

    for &sid in &emitted {
        let i = sec_index[sid.0 as usize] as usize;
        let s = asm.section(sid);
        if s.kind == SectionKind::Nobits {
            // No file space, but the offset still has to look plausible.
            shdrs[i].offset = buf.len();
            continue;
        }
        buf.pad_to(shdrs[i].addralign.max(1));
        shdrs[i].offset = buf.len();
        if let Some((_, data)) = compressed.remove(&sid) {
            buf.out.extend_from_slice(&data);
        } else {
            asm.append_section(sid, &mut buf.out);
        }
        debug_assert_eq!(
            buf.len() - shdrs[i].offset,
            shdrs[i].size,
            "section bytes disagree with layout"
        );
    }

    let mips = asm.target().elf_machine() == EM_MIPS;
    let n32 = mips && class == Class::Elf32 && rela;
    let mips64el = mips && class == Class::Elf64 && !big_endian;
    for (sid, idx) in &rela_for {
        buf.pad_to(class.table_align());
        shdrs[*idx as usize].offset = buf.len();
        for r in &relocs_by_section[sid.0 as usize] {
            let sym = r.symbol.map_or(0, |id| sym_index[id.0 as usize]);
            buf.addr(r.offset);
            match class {
                // ELF32 packs the symbol index into the top 24 bits and the
                // type into the low 8, not the 32/32 split ELF64 uses.
                Class::Elf32 => buf.u32(elf32_info(sym, r.kind)?),
                // MIPS n64 splits the 64-bit info into a 32-bit symbol and
                // four one-byte fields — the special symbol, the third type,
                // the second type and the primary type — which is why the
                // backend packs up to three types into `kind`, one per byte.
                // Big-endian that is bit-for-bit the standard packing;
                // little-endian it is not.
                Class::Elf64 if mips64el => {
                    buf.out.extend_from_slice(&sym.to_le_bytes());
                    let (t2, t3) = ((r.kind >> 8) as u8, (r.kind >> 16) as u8);
                    buf.out.extend_from_slice(&[0, t3, t2, r.kind as u8]);
                }
                Class::Elf64 => buf.u64(((sym as u64) << 32) | r.kind as u64),
            }
            // Under REL the addend lives in the field instead; the layout pass
            // has already written it there.
            if rela {
                buf.saddr(r.addend);
            }
            // n32 carries the same composite operations as n64, one
            // ELF32 RELA entry per operation. Only the first names the
            // symbol and addend. Each subsequent operation takes the
            // preceding result at the same address as its input.
            if n32 {
                let mut rest = r.kind >> 8;
                while rest != 0 {
                    buf.addr(r.offset);
                    buf.u32(rest & 0xff);
                    buf.saddr(0);
                    rest >>= 8;
                }
            }
        }
        let sh = &mut shdrs[*idx as usize];
        sh.size = buf.len() - sh.offset;
    }

    if let Some(idx) = addrsig {
        let sh = &mut shdrs[idx];
        sh.link = symtab_idx;
        sh.offset = buf.len();
        buf.out.extend(asm.addrsig.bytes(|id| {
            let i = sym_index[id.0 as usize];
            (i != 0).then_some(i)
        }));
        sh.size = buf.len() - sh.offset;
    }

    buf.pad_to(class.table_align());
    shdrs[symtab_idx as usize].offset = buf.len();
    // The reserved null symbol.
    for _ in 0..class.sym_size() {
        buf.u8(0);
    }
    for s in &syms {
        // Elf32_Sym and Elf64_Sym do not merely differ in width: the value and
        // size move ahead of info/other/shndx in the 32-bit form.
        match class {
            Class::Elf32 => {
                buf.u32(s.name);
                buf.u32(s.value as u32);
                buf.u32(s.size as u32);
                buf.u8(s.info);
                buf.u8(s.other);
                buf.u16(s.shndx.fields().0);
            }
            Class::Elf64 => {
                buf.u32(s.name);
                buf.u8(s.info);
                buf.u8(s.other);
                buf.u16(s.shndx.fields().0);
                buf.u64(s.value);
                buf.u64(s.size);
            }
        }
    }

    if let Some(idx) = symtab_shndx {
        buf.pad_to(4);
        shdrs[idx].offset = buf.len();
        buf.u32(0);
        for s in &syms {
            buf.u32(s.shndx.fields().1);
        }
    }

    shdrs[strtab_idx as usize].offset = buf.len();
    shdrs[strtab_idx as usize].size = strtab.bytes.len() as u64;
    buf.out.extend_from_slice(&strtab.bytes);

    shdrs[shstrtab_idx as usize].offset = buf.len();
    shdrs[shstrtab_idx as usize].size = shstrtab.bytes.len() as u64;
    buf.out.extend_from_slice(&shstrtab.bytes);

    buf.pad_to(class.table_align());
    let shoff = buf.len();
    for sh in &shdrs {
        buf.u32(sh.name);
        buf.u32(sh.ty);
        buf.addr(sh.flags);
        buf.addr(sh.addr);
        buf.addr(sh.offset);
        buf.addr(sh.size);
        buf.u32(sh.link);
        buf.u32(sh.info);
        buf.addr(sh.addralign);
        buf.addr(sh.entsize);
    }

    // ---- header -----------------------------------------------------------
    let mut hdr = Buf {
        out: Vec::new(),
        big_endian,
        class,
    };
    let mut ident = [0u8; EI_NIDENT];
    ident[0..4].copy_from_slice(b"\x7fELF");
    ident[4] = match class {
        Class::Elf32 => ELFCLASS32,
        Class::Elf64 => ELFCLASS64,
    };
    ident[5] = if big_endian { ELFDATA2MSB } else { ELFDATA2LSB };
    ident[6] = EV_CURRENT;
    ident[7] = asm.target().elf_osabi();
    if ident[7] == 0
        && (asm.elf_symbols.gnu_osabi
            || shdrs
                .iter()
                .any(|s| s.flags & (SHF_GNU_RETAIN | SHF_GNU_MBIND) != 0))
    {
        ident[7] = 3; // ELFOSABI_GNU
    }
    hdr.out.extend_from_slice(&ident);
    hdr.u16(ET_REL);
    hdr.u16(asm.target().elf_machine());
    hdr.u32(EV_CURRENT as u32);
    hdr.addr(0); // e_entry
    hdr.addr(0); // e_phoff
    hdr.addr(shoff);
    let (arch, state) = asm.target_state();
    let flags = arch.elf_flags(state);
    #[cfg(feature = "powerpc")]
    let flags = asm.elf_symbols.ppc_abi.unwrap_or(flags);
    hdr.u32(flags);
    hdr.u16(class.ehdr_size() as u16);
    hdr.u16(0); // e_phentsize
    hdr.u16(0); // e_phnum
    hdr.u16(class.shdr_size() as u16);
    hdr.u16(shnum);
    hdr.u16(shstrndx);
    buf.out[..class.ehdr_size() as usize].copy_from_slice(&hdr.out);

    Ok(buf.out)
}

pub(crate) fn elf_flags(f: &crate::section::SectionFlags) -> u64 {
    let mut v = 0;
    if f.alloc {
        v |= SHF_ALLOC;
    }
    if f.write {
        v |= SHF_WRITE;
    }
    if f.exec {
        v |= SHF_EXECINSTR;
    }
    if f.merge {
        v |= SHF_MERGE;
    }
    if f.strings {
        v |= SHF_STRINGS;
    }
    if f.group {
        v |= SHF_GROUP;
    }
    if f.tls {
        v |= SHF_TLS;
    }
    v
}

/// Collects the symbols worth writing, locals first as ELF requires.
///
/// Returns the symbols and the index of the last local, which becomes the
/// symbol table's `sh_info`.
fn collect_symbols<'a>(
    asm: &'a Assembler,
    sec_index: &[u32],
    strtab: &mut StrTab<'a>,
    groups: &[Group],
) -> (Vec<OutSym>, u32) {
    let mut locals = Vec::new();
    let mut globals = Vec::new();
    // Relocations normally name a local label's section instead, but some
    // have to name the label itself (see `RelocSymbol`), and those labels
    // have to be written even when the assembler made them up.
    let mut named = vec![false; asm.symbols.len()];
    // MIPS o32 uses `$` for assembler-local names. n32 and n64 use `.L`.
    let mips_o32 = asm.target().elf_machine() == EM_MIPS && asm.target().initial_state().bits == 32;
    for id in asm.relocs.iter().filter_map(|r| r.symbol) {
        named[id.0 as usize] = true;
    }
    for id in &asm.addrsig.symbols {
        named[id.0 as usize] = true;
    }
    let mut temps = 0;
    let mut files = asm.elf_symbols.files.iter().peekable();
    let file = |strtab: &mut StrTab<'a>, name: &'a str| OutSym {
        id: None,
        name: strtab.add(name),
        info: (STB_LOCAL << 4) | STT_FILE,
        other: 0,
        shndx: SymbolSection::Absolute,
        value: 0,
        size: 0,
    };

    for (id, sym) in asm.symbols.iter() {
        while let Some((_, name)) = files.next_if(|(before, _)| *before <= id.0 as usize) {
            locals.push(file(strtab, name));
        }
        if asm.elf_symbols.omitted.contains(&id) {
            continue;
        }
        let raw = asm
            .interner
            .get(*asm.elf_symbols.renamed.get(&id).unwrap_or(&sym.name));
        let is_synthetic = raw.contains('\u{0}') && sym.ty != SymType::Section;
        // Numeric local labels, the anonymous labels standing in for `.` and
        // the ones behind a RISC-V `la` are assembler bookkeeping; they reach
        // the object file only when a relocation names them, under a name in
        // llvm-mc's style.
        let raw = if sym.local_number.is_some() || is_synthetic {
            if !named[id.0 as usize] {
                continue;
            }
            let temp_name = format!(".Ltmp{temps}");
            temps += 1;
            Cow::Owned(temp_name)
        } else {
            Cow::Borrowed(raw)
        };
        // A symbol declared global and never defined is written even if
        // nothing refers to it, as both references write it: it makes the
        // linker pull in whatever defines it, which is what the
        // `.globl __do_copy_data` avr-gcc and Clang emit is for. GNU as
        // writes one that `.type`, `.size`, `.local` or a visibility named
        // too, as a global undefined symbol; `.weak` alone it leaves out, as
        // it does any weak symbol nothing refers to, and a `.L` name, which
        // is the assembly's own. llvm-mc splits from it three ways: it keeps
        // the weak one, leaves out the one only `.size` named, and makes the
        // one `.local` named a local undefined symbol. NASM has no spelling
        // for any of this — an undefined symbol there was declared `extern`
        // — and leaves one nothing refers to out of the object, so the NASM
        // dialect does the same.
        let local_name = raw.starts_with(".L") || (mips_o32 && raw.starts_with('$'));
        let keep_undefined = asm.options.dialect != crate::lexer::Dialect::Nasm
            && (sym.binding == Binding::Global
                || (sym.declared && sym.binding != Binding::Weak && !local_name));
        if !sym.is_defined() && !sym.used && !keep_undefined {
            continue;
        }
        // A `.L` label is local to the assembly, by the ELF convention GNU as
        // and llvm-mc both follow, unless a relocation has to name it.
        if !asm.options.keep_locals
            && local_name
            && sym.binding == Binding::Local
            && sym.is_defined()
            && !named[id.0 as usize]
        {
            continue;
        }

        let (shndx, value) = match &sym.value {
            SymbolValue::Register(_) => continue,
            SymbolValue::Label { section, .. } => {
                let idx = sec_index[section.0 as usize];
                if idx == SHN_UNDEF {
                    continue;
                }
                (
                    SymbolSection::Index(idx),
                    asm.symbol_addr(id).unwrap_or(0) as u64,
                )
            }
            SymbolValue::Common { align, .. } if asm.elf_symbols.large_common.contains(&id) => {
                (SymbolSection::LargeCommon, *align)
            }
            SymbolValue::Common { align, .. } => (SymbolSection::Common, *align),
            // An alias of a label belongs to its section. An alias of an
            // undefined symbol has no value ELF can represent. GNU as
            // writes its target as undefined and omits the alias itself.
            SymbolValue::Expr(e) => match asm.symbol_target_section(id) {
                Some((section, off)) => match sec_index[section.0 as usize] {
                    SHN_UNDEF => continue,
                    idx => (SymbolSection::Index(idx), off),
                },
                None => {
                    let Some(n) = asm
                        .symbol_number(id)
                        .or_else(|| asm.placement_free_value(*e))
                    else {
                        continue;
                    };
                    (SymbolSection::Absolute, n as u64)
                }
            },
            SymbolValue::Undefined => (SymbolSection::Index(SHN_UNDEF), 0),
        };

        if asm.options.strip_local_absolute
            && matches!(shndx, SymbolSection::Absolute)
            && sym.binding == Binding::Local
            && !named[id.0 as usize]
        {
            continue;
        }
        let bind = match sym.binding {
            _ if asm.elf_symbols.unique.contains(&id)
                && !matches!(
                    sym.value,
                    SymbolValue::Common { .. } | SymbolValue::Undefined
                )
                && !(sym.declared_local && sym.binding == Binding::Local) =>
            {
                STB_GNU_UNIQUE
            }
            // ELF has no local common blocks. A late .local affects a
            // replacement definition, but leaves a retained block global.
            Binding::Local if matches!(sym.value, SymbolValue::Common { .. }) => STB_GLOBAL,
            // An undefined symbol is the linker's to find, so it is global
            // whether or not the source said `.globl`, as in both references;
            // a linker refuses a local one.
            Binding::Local if !sym.is_defined() => STB_GLOBAL,
            Binding::Local => STB_LOCAL,
            Binding::Global => STB_GLOBAL,
            Binding::Weak => STB_WEAK,
        };
        // A Thumb function is marked by its type and low bit; the target
        // decides that from what it recorded on the label.
        let (sym_ty, value) =
            asm.target()
                .elf_symbol(sym.target_flags, sym.ty, sym.is_defined(), value);
        // A label in a thread-local section is thread-local whatever `.type`
        // said, as in GNU as; the section symbol standing for the section as
        // a whole is not, since it names the section rather than a variable
        // the linker copies into each thread's block.
        let sym_ty = if sym_ty != SymType::Section && asm.is_thread_local(id) {
            SymType::Tls
        } else {
            sym_ty
        };
        let ty = match sym_ty {
            SymType::NoType => STT_NOTYPE,
            SymType::Object
                if asm.options.elf_stt_common
                    && matches!(shndx, SymbolSection::Common | SymbolSection::LargeCommon) =>
            {
                STT_COMMON
            }
            SymType::Object => STT_OBJECT,
            SymType::Func => STT_FUNC,
            SymType::GnuIfunc => STT_GNU_IFUNC,
            SymType::Section => STT_SECTION,
            SymType::File => STT_FILE,
            SymType::Tls => STT_TLS,
        };
        let other = match sym.visibility {
            Visibility::Default => 0,
            Visibility::Internal => 1,
            Visibility::Hidden => 2,
            Visibility::Protected => 3,
        };
        #[cfg(feature = "powerpc")]
        let other = if asm.elf_symbols.ppc_abi == Some(2) {
            other | (sym.target_flags & 0xe0)
        } else {
            other
        };
        let size = asm.symbol_size(id).unwrap_or(0) as u64;

        // A section symbol is named by its section, not by a string of its own.
        let name = if sym.ty == SymType::Section {
            0
        } else {
            strtab.add(raw)
        };

        let out = OutSym {
            id: Some(id),
            name,
            info: (bind << 4) | ty,
            other,
            shndx,
            value,
            size,
        };
        if bind == STB_LOCAL {
            locals.push(out);
        } else {
            globals.push(out);
        }
    }

    locals.extend(files.map(|(_, name)| file(strtab, name)));

    // A signature need not be a label. If the symbol is otherwise absent,
    // GNU as defines a local symbol on the group itself. This also covers
    // assembler-local .L names that were omitted above.
    if !groups.is_empty() {
        let written: std::collections::HashSet<_> =
            locals.iter().chain(&globals).filter_map(|s| s.id).collect();
        for group in groups {
            if !written.contains(&group.signature) {
                locals.push(OutSym {
                    id: Some(group.signature),
                    name: strtab.add(asm.interner.get(asm.symbols.get(group.signature).name)),
                    info: (STB_LOCAL << 4) | STT_NOTYPE,
                    other: 0,
                    shndx: SymbolSection::Index(group.index),
                    value: 0,
                    size: 0,
                });
            }
        }
    }

    // Mapping symbols are untyped locals, one per change between code and
    // data; see `crate::mapping`. One in a thread-local section is
    // thread-local as well, since GNU as decides that from the section
    // whatever the symbol stands for.
    for m in &asm.mapping_symbols {
        let shndx = sec_index[m.section.0 as usize];
        if shndx == SHN_UNDEF {
            continue;
        }
        let ty = if asm.section(m.section).flags.tls {
            STT_TLS
        } else {
            STT_NOTYPE
        };
        locals.push(OutSym {
            id: None,
            name: strtab.add(m.name),
            info: (STB_LOCAL << 4) | ty,
            other: 0,
            shndx: SymbolSection::Index(shndx),
            value: m.offset,
            size: 0,
        });
    }

    // The first file symbol precedes other locals. Sort section symbols
    // just after it, preserving subsequent files among their local labels.
    let first = usize::from(!asm.elf_symbols.files.is_empty());
    locals[first..].sort_by_key(|s| (s.info & 0xf) != STT_SECTION);

    // SPARC ELF register symbols (Linker and Libraries Guide,
    // table 12-22). A declaration reserves the register without
    // initializing it. No string-table entry is used for #scratch.
    #[cfg(feature = "sparc")]
    for (&reg, &declaration) in &asm.elf_symbols.sparc_registers {
        use crate::elf_symbols::SparcRegister;
        const STT_SPARC_REGISTER: u8 = 13;
        let name = match declaration {
            SparcRegister::Ignore => continue,
            SparcRegister::Scratch => 0,
            SparcRegister::Named(n) => strtab.add(asm.interner.get(n)),
        };
        globals.push(OutSym {
            id: None,
            name,
            info: (STB_GLOBAL << 4) | STT_SPARC_REGISTER,
            other: 0,
            shndx: SymbolSection::Index(SHN_UNDEF),
            value: u64::from(reg),
            size: 0,
        });
    }
    let first_global = locals.len() as u32;
    locals.extend(globals);
    (locals, first_global)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_section_count_and_name_index_have_separate_thresholds() {
        for (count, expected, extended) in [
            (0xfeff, (0xfeff, 0xfefe), (0, 0)),
            (0xff00, (0, 0xfeff), (0xff00, 0)),
            (0xff01, (0, SHN_XINDEX), (0xff01, 0xff00)),
            (0x10001, (0, SHN_XINDEX), (0x10001, 0x10000)),
        ] {
            let mut null = Shdr::default();
            assert_eq!(section_numbers(count, count - 1, &mut null), expected);
            assert_eq!((null.size, null.link), extended);
        }
    }

    #[test]
    fn elf32_relocations_cannot_truncate_a_large_symbol_index() {
        assert_eq!(elf32_info(0x00ff_ffff, 0x1234).unwrap(), 0xffff_ff34);
        assert!(elf32_info(0x0100_0000, 1).is_err());
    }

    #[test]
    fn reserved_symbol_indices_do_not_alias_real_sections() {
        use SymbolSection::*;
        assert_eq!(Index(0xfeff).fields(), (0xfeff, 0));
        assert_eq!(Absolute.fields(), (SHN_ABS, 0));
        assert_eq!(Common.fields(), (SHN_COMMON, 0));
        for i in [0xff00, 0xfff1, 0xfff2, 0xffff, 0x10000] {
            assert_eq!(Index(i).fields(), (SHN_XINDEX, i));
        }
    }

    #[cfg(feature = "x86")]
    #[test]
    fn extended_groups_relocations_and_symbols_retain_their_full_indices() {
        use crate::assembler::Options;
        use crate::directives::elf::SectionKey;
        use crate::section::SectionFlags;

        let mut asm = Assembler::new(crate::arch::lookup("x86-64").unwrap(), Options::new());
        // Keep section creation cheap and avoid parsing 65,535 directives.
        let name = asm.interner.intern(".empty");
        for i in 0..65535 {
            let id = asm.get_or_create_keyed_section(
                name,
                SectionKind::Progbits,
                SectionFlags::default(),
                1,
                SectionKey {
                    unique: Some(i),
                    ..Default::default()
                },
            );
            asm.section_mut(id).explicit = true;
        }
        asm.assemble_str(
            "large.s",
            ".section .text.high,\"axG\",@progbits,group,comdat\n\
             .globl high\nhigh: .long external\n",
        );
        assert!(asm.finish(), "{}", asm.diags.render(&asm.sm, false));
        let bytes = build(&asm).unwrap();
        let half = |i: usize| u16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
        let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
        let header = |i: usize| word(40) + 64 * i;
        assert_eq!((half(60), half(62)), (0, SHN_XINDEX));
        let count = word(header(0) + 32);
        assert_eq!(header(count), bytes.len());
        assert_eq!(word(header(0) + 40), count - 1);
        let group = 65536;
        let rela = group + 2;
        let symtab = rela + 1;
        let indices = symtab + 1;
        assert_eq!(word(header(group) + 4), SHT_GROUP as usize);
        let members = word(header(group) + 24);
        assert_eq!((word(members + 4), word(members + 8)), (group + 1, rela));
        assert_eq!(word(header(rela) + 40), symtab);
        assert_eq!(word(header(rela) + 44), group + 1);
        assert_eq!(word(header(indices) + 4), SHT_SYMTAB_SHNDX as usize);
        assert_eq!(word(header(indices) + 40), symtab);
        let start = word(header(indices) + 24);
        let n = word(header(symtab) + 32) / 24;
        assert_eq!(word(header(indices) + 32), 4 * n);
        let mut extended = Vec::new();
        for i in 0..n {
            let section = half(word(header(symtab) + 24) + 24 * i + 6);
            let index = word(start + 4 * i);
            if section == SHN_XINDEX {
                extended.push(index);
            } else {
                assert_eq!(index, 0);
            }
        }
        assert_eq!(extended, [group, group + 1]);
    }
}
