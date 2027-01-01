//! Linking assembled objects into a program, through the qld linker.
//!
//! An assembler stops at a relocatable object: the addresses are not final,
//! nothing has resolved a reference from one file to another, and no loader
//! will run it. qld is a linker written in Rust, and a library as well as a
//! program, so the step that turns objects into an executable can happen in
//! the process that assembled them. [`link`] takes object bytes and returns
//! the bytes of the image, with no temporary file anywhere in between, and
//! everything qld has to say about the link arrives as ordinary rsasm
//! diagnostics rather than on a standard stream of its own.
//!
//! This module is the whole of the `link` cargo feature, and qld is the
//! whole of rsasm's dependency list. Building with `--no-default-features`
//! leaves both out.

use crate::diag::{DiagBag, Diagnostic, Severity};
use crate::output::{Format, LinkImage};
use crate::source::Span;
use qld::elf::read::consts::{
    EM_68K, EM_386, EM_AARCH64, EM_ARM, EM_LOONGARCH, EM_PPC64, EM_RISCV, EM_S390, EM_X86_64,
};
use std::path::PathBuf;

/// What the link produces.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
#[non_exhaustive]
pub enum Kind {
    /// The default executable. Static on ELF, a PE executable on Windows,
    /// and an ld64-style PIE on Apple platforms.
    #[default]
    StaticExecutable,
    /// An executable that a dynamic loader completes, at a fixed address.
    Executable,
    /// A position-independent executable. Without a dynamic linker it is a
    /// static PIE.
    Pie,
    /// A shared library, DLL or dylib.
    Shared,
    /// A loadable Mach-O bundle.
    Bundle,
}

/// How to link: everything [`link`] needs beyond the objects themselves.
///
/// Build it with [`Options::new`] and the `with_*` methods; the struct is
/// `#[non_exhaustive]` because it will grow as more of qld is reached.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct Options {
    kind: Kind,
    target: Option<(Format, u16)>,
    output: Option<PathBuf>,
    image: Option<LinkImage>,
    scripts: Vec<PathBuf>,
    gc_sections: bool,
    entry: Option<String>,
    libraries: Vec<String>,
    search_paths: Vec<PathBuf>,
    dynamic_linker: Option<PathBuf>,
    #[cfg(feature = "compression")]
    debug_compression: crate::assembler::DebugCompression,
}

impl Options {
    /// Options for a static ELF executable with the target's usual entry
    /// symbol, no libraries and no search path.
    pub fn new() -> Options {
        Options::default()
    }

    /// What the link produces.
    pub fn with_kind(mut self, kind: Kind) -> Options {
        self.kind = kind;
        self
    }

    /// The object format and machine being linked, the machine named by
    /// its ELF number as
    /// [`arch::Architecture::elf_machine`](crate::arch::Architecture::elf_machine)
    /// gives it. [`supports`] says which pairs qld accepts.
    ///
    /// This is optional for ELF. qld infers the ABI, including the class
    /// and byte order, from the input. Specify the target for COFF or
    /// Mach-O to select the corresponding linker backend.
    pub fn with_target(mut self, format: Format, elf_machine: u16) -> Options {
        self.target = Some((format, elf_machine));
        self
    }

    /// Render a static ELF link as firmware or an AmigaDOS load file.
    /// An Amiga Hunk image requires m68k objects.
    pub fn with_image(mut self, image: LinkImage) -> Options {
        self.image = Some(image);
        self
    }

    /// Apply an ELF linker script (`-T`). Scripts are read in order.
    pub fn with_script(mut self, path: impl Into<PathBuf>) -> Options {
        self.scripts.push(path.into());
        self
    }

    /// Discard unreferenced input sections during linking.
    pub fn with_gc_sections(mut self, enabled: bool) -> Options {
        self.gc_sections = enabled;
        self
    }

    /// Name the image for metadata such as a dylib's install name.
    /// The linker returns the bytes in memory and never writes this file.
    pub fn with_output_name(mut self, name: impl Into<PathBuf>) -> Options {
        self.output = Some(name.into());
        self
    }

    /// The entry symbol, as `-e` names it. Defaults include `_start` for
    /// ELF and `_main` for Mach-O. PE uses the target's CRT startup symbol.
    pub fn with_entry(mut self, symbol: impl Into<String>) -> Options {
        self.entry = Some(symbol.into());
        self
    }

    /// A library to link against, as `-l` names it: `c` for `libc`, or a
    /// name starting with `:` for an exact file name in the search path,
    /// which is how a startup file such as `:crt1.o` is reached.
    ///
    /// Libraries are searched in the order they were added, after every
    /// object.
    pub fn with_library(mut self, name: impl Into<String>) -> Options {
        self.libraries.push(name.into());
        self
    }

    /// A directory to search for libraries in, as `-L` names it.
    pub fn with_search_path(mut self, dir: impl Into<PathBuf>) -> Options {
        self.search_paths.push(dir.into());
        self
    }

    /// Compress the final ELF image's debug sections after relocation.
    #[cfg(feature = "compression")]
    pub fn with_debug_compression(mut self, mode: crate::assembler::DebugCompression) -> Options {
        self.debug_compression = mode;
        self
    }

    /// The program interpreter to record, as `--dynamic-linker` names it.
    /// Setting it is what makes a [`Kind::Pie`] link a dynamic one rather
    /// than a static PIE.
    pub fn with_dynamic_linker(mut self, path: impl Into<PathBuf>) -> Options {
        self.dynamic_linker = Some(path.into());
        self
    }
}

/// A link that produced no program.
///
/// The individual problems have already been reported to the [`DiagBag`]
/// [`link`] was given; this is what remains to say about the run as a
/// whole, so that a driver can fail with it rather than panic.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Error {
    /// What went wrong, in qld's words.
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// Whether the linker accepts this object format and ELF machine number.
///
/// The ELF machine number comes from
/// [`Architecture::elf_machine`](crate::arch::Architecture::elf_machine)
/// even for COFF and Mach-O. An ELF machine can have multiple ABIs, such
/// as x86-64 and x32. qld checks the actual objects at link time.
pub fn supports(format: Format, elf_machine: u16) -> bool {
    match format {
        Format::Elf => matches!(
            elf_machine,
            EM_386
                | EM_X86_64
                | EM_ARM
                | EM_AARCH64
                | EM_RISCV
                | EM_PPC64
                | EM_68K
                | EM_S390
                | EM_LOONGARCH
        ),
        Format::Coff => matches!(elf_machine, EM_386 | EM_X86_64 | EM_AARCH64),
        Format::MachO => matches!(elf_machine, EM_X86_64 | EM_AARCH64),
        _ => false,
    }
}

/// Links `objects` into a program and returns its bytes.
///
/// Each object is a name to show in diagnostics — normally the file the
/// assembler would have written — and the bytes of a relocatable object, in
/// the order they should be linked. Libraries named in `options` are
/// searched after all of them.
///
/// Warnings and errors from the link are emitted into `diags`, in qld's
/// deterministic order, and rendered by
/// [`DiagBag::render`](crate::diag::DiagBag::render) like any other rsasm
/// diagnostic. A failure is an [`Error`], never a panic and never a message
/// on a standard stream: the link qld runs here reads no environment
/// variable, writes nothing and does not exit the process.
///
/// # Errors
///
/// Returns an [`Error`] when the link did not produce an image, whether
/// because errors were reported, because an input could not be read, or
/// because qld does not implement what was asked of it.
pub fn link(
    objects: Vec<(String, Vec<u8>)>,
    options: &Options,
    diags: &mut DiagBag,
) -> Result<Vec<u8>, Error> {
    let mut request = qld::LinkOptions::new();
    request.kind = match (options.kind, options.dynamic_linker.is_some()) {
        (Kind::StaticExecutable, _) => qld::OutputKind::StaticExecutable,
        (Kind::Executable, _) => qld::OutputKind::Executable,
        (Kind::Pie, true) => qld::OutputKind::Pie,
        (Kind::Pie, false) => qld::OutputKind::StaticPie,
        (Kind::Shared | Kind::Bundle, _) => qld::OutputKind::Shared,
    };
    configure_target(&mut request, options)?;
    request.output = options.output.clone();
    request.gc_sections = options.gc_sections;
    #[cfg(feature = "compression")]
    {
        request.compress_debug_sections = options.debug_compression.qld();
    }
    request.entry = options.entry.clone();
    request.dynamic_linker = options.dynamic_linker.clone();
    request.search_paths = options.search_paths.clone();
    for (name, mut bytes) in objects {
        prepare_x86_64_elf(&name, &mut bytes, diags)?;
        request.push_input(
            qld::InputKind::bytes(name, bytes),
            qld::InputAttrs::default(),
        );
    }
    for path in &options.scripts {
        request.push_input(
            qld::InputKind::Script(path.clone()),
            qld::InputAttrs::default(),
        );
    }
    for name in &options.libraries {
        // `-l:libfoo.a` names a file rather than a library, and is how a
        // startup file such as `crt1.o` is found in a search directory.
        let kind = match name.strip_prefix(':') {
            Some(file) => qld::InputKind::LibraryExact(file.to_string()),
            None => qld::InputKind::Library(name.clone()),
        };
        request.push_input(kind, qld::InputAttrs::default());
    }

    // A sink of qld's own, drained afterwards: qld reports from several
    // threads at once, so the diagnostics are collected first and put into
    // the `DiagBag` in qld's deterministic order.
    let sink = qld::diag::Collect::new();
    let image = qld::link_to_memory(&request, &sink);
    for diagnostic in sink.take_sorted() {
        report(diags, diagnostic);
    }
    image.map_err(|error| Error {
        message: error.to_string(),
    })
}

/// Check x86-64 ELF features that qld 0.2.1 cannot handle directly.
fn prepare_x86_64_elf(name: &str, bytes: &mut [u8], diags: &mut DiagBag) -> Result<(), Error> {
    use crate::output::elf::SHN_X86_64_LCOMMON;
    use qld::elf::read::{Elf64Le, ObjectFile, Source, consts::SHN_COMMON};

    if !bytes.starts_with(b"\x7fELF\x02\x01") || bytes.get(18..20) != Some(&EM_X86_64.to_le_bytes())
    {
        return Ok(());
    }
    let Ok(object) = ObjectFile::<Elf64Le>::parse(bytes, Source::new(name.as_ref())) else {
        return Ok(()); // qld reports malformed inputs in its usual pass
    };
    // Concatenating independent SFrame indices would leave callers with
    // wrong frame lookups. The linker must merge and sort the entries.
    if object
        .elf()
        .sections()
        .iter()
        .any(|s| s.sh_type == qld::elf::read::consts::SHT_GNU_SFRAME)
    {
        let message = format!("{name} contains SFrame data that --link cannot merge");
        diags.error(
            Span::DUMMY,
            format!("{message}. Use GNU ld with SFrame v3 support or assemble with --gsframe=no"),
        );
        return Err(Error { message });
    }
    // Give qld ordinary common indices so it still coalesces tentative
    // definitions and respects their sizes and alignments. External ELF
    // objects retain the processor-specific index and placement hint.
    if object.symbol_count() == 0 {
        return Ok(());
    }
    let Ok(table) = object
        .elf()
        .section_header(object.symbols().section_index())
    else {
        return Ok(());
    };
    // ObjectFile validated the offset, length and ELF64 record width.
    let start = table.sh_offset as usize;
    for sym in bytes[start..][..table.sh_size as usize]
        .as_chunks_mut::<24>()
        .0
    {
        if sym[6..8] == SHN_X86_64_LCOMMON.to_le_bytes() {
            sym[6..8].copy_from_slice(&SHN_COMMON.to_le_bytes());
        }
    }
    Ok(())
}

/// ELF class and endianness must come from the object. In particular
/// EM_RISCV covers both XLENs and EM_PPC64 covers both byte orders.
fn configure_target(request: &mut qld::LinkOptions, options: &Options) -> Result<(), Error> {
    use qld::args::darwin::MachOutputType;

    let format = options.target.map_or(Format::Elf, |(format, _)| format);
    if options.kind == Kind::Bundle && format != Format::MachO {
        return Err(Error {
            message: "a bundle requires Mach-O objects".into(),
        });
    }
    if options.dynamic_linker.is_some() && format != Format::Elf {
        return Err(Error {
            message: "`--dynamic-linker` requires ELF output".into(),
        });
    }
    if !options.scripts.is_empty() && format != Format::Elf {
        return Err(Error {
            message: "linker scripts require ELF input".into(),
        });
    }
    if let Some(image) = options.image {
        if format != Format::Elf
            || options.kind != Kind::StaticExecutable
            || options.dynamic_linker.is_some()
        {
            return Err(Error {
                message: "firmware and Hunk images require a static ELF link".into(),
            });
        }
        use qld::args::OutputFormat;
        request.output_format = Some(match image {
            LinkImage::Binary => OutputFormat::Binary,
            LinkImage::IntelHex => OutputFormat::Ihex,
            LinkImage::SRecord => OutputFormat::Srec,
            LinkImage::AmigaHunk => {
                if options.target.is_some_and(|(_, machine)| machine != EM_68K) {
                    return Err(Error {
                        message: "Amiga Hunk output requires m68k".into(),
                    });
                }
                // Keep the ELF backend for in-memory output. Its amigahunk
                // writer translates m68k relocations into loader fixups.
                OutputFormat::Bfd("amigahunk".into())
            }
        });
    }
    let Some((format, machine)) = options.target else {
        return Ok(());
    };
    if !supports(format, machine) {
        return Err(Error {
            message: format!("unsupported link target {format:?} for machine {machine}"),
        });
    }
    if format == Format::Elf {
        return Ok(());
    }

    // All supported PE and Mach-O machines are little-endian.
    let mut target = match machine {
        EM_AARCH64 => qld::Target::AARCH64_LINUX,
        EM_386 => {
            let mut target = qld::Target::X86_64_LINUX;
            target.arch = qld::Architecture::X86;
            target.pointer_width = qld::PointerWidth::Bits32;
            target
        }
        _ => qld::Target::X86_64_LINUX,
    };
    if format == Format::MachO {
        target.format = qld::BinaryFormat::MachO;
        target.os = qld::OperatingSystem::Darwin;
        request.flavor = qld::args::Flavor::Darwin;
        request.darwin.output_type = match options.kind {
            Kind::Shared => MachOutputType::Dylib,
            Kind::Bundle => MachOutputType::Bundle,
            _ => MachOutputType::Execute,
        };
    } else {
        target.format = qld::BinaryFormat::Pe;
        target.os = qld::OperatingSystem::Windows;
    }
    request.target = Some(target);
    Ok(())
}

/// Turns one of qld's diagnostics into rsasm's.
///
/// A linker diagnostic points into an object file, not into assembly
/// source, so every one of them carries a dummy span and renders as the
/// message alone. Whatever qld attaches underneath a message — further
/// locations, the `>>>` context lines, its notes — becomes a note of its
/// own, since rsasm's notes are labels on a source snippet and there is no
/// snippet to label.
fn report(diags: &mut DiagBag, diagnostic: qld::Diagnostic) {
    let severity = match diagnostic.severity {
        qld::Severity::Error => Severity::Error,
        qld::Severity::Warning => Severity::Warning,
        _ => Severity::Note,
    };
    let message = match diagnostic.locations.first() {
        Some(location) => format!("{location}: {}", diagnostic.message),
        None => diagnostic.message.clone(),
    };
    diags.emit(Diagnostic::new(severity, Span::DUMMY, message));
    let rest = diagnostic
        .locations
        .iter()
        .skip(1)
        .map(ToString::to_string)
        .chain(diagnostic.details.iter().cloned())
        .chain(diagnostic.notes.iter().cloned());
    for note in rest {
        diags.emit(Diagnostic::new(Severity::Note, Span::DUMMY, note));
    }
}
