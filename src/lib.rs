//! rsasm — a multi-syntax, multi-architecture assembler.
//!
//! ```
//! # // Hidden: the example needs a backend, and each one is a cargo feature.
//! # #[cfg(feature = "x86")] {
//! use rsasm::{arch, assembler::{Assembler, Options}, section::SectionId};
//!
//! let mut asm = Assembler::new(arch::lookup("x86-64").unwrap(), Options::new());
//! asm.assemble_str("example.s", "movq %rbx, %rax\nret\n");
//! assert!(asm.finish());
//! assert_eq!(asm.section_bytes(SectionId(0)), vec![0x48, 0x89, 0xd8, 0xc3]);
//! # }
//! ```
//!
//! The pipeline is [`lexer`] to a parser to an architecture backend
//! ([`arch`]), which produces [`section`] fragments that the layout resolves
//! into bytes and relocations for [`output`]. With the `link` feature there
//! is one more stage after that, which hands the object to the qld linker
//! and gets a program back.
//!
//! # What is public API
//!
//! rsasm is an assembler first and a library second, and almost all of it is
//! an implementation detail: the opcode tables, the operand parsers, the
//! expression arena, the macro engine and the layout are free to change in
//! any release. Only the following is API, and only it is documented here:
//!
//! * [`assembler::Assembler`], and the methods that drive it —
//!   [`new`](assembler::Assembler::new),
//!   [`assemble_str`](assembler::Assembler::assemble_str),
//!   [`assemble_path`](assembler::Assembler::assemble_path),
//!   [`assemble_file`](assembler::Assembler::assemble_file),
//!   [`assemble_prelude`](assembler::Assembler::assemble_prelude),
//!   [`finish`](assembler::Assembler::finish),
//!   [`section_bytes`](assembler::Assembler::section_bytes),
//!   [`diags`](assembler::Assembler::diags),
//!   [`print_output`](assembler::Assembler::print_output),
//!   [`source_map`](assembler::Assembler::source_map),
//!   [`options`](assembler::Assembler::options) and
//!   [`target`](assembler::Assembler::target).
//! * [`assembler::Options`], built with
//!   [`Options::new`](assembler::Options::new) and its `with_*` methods, the
//!   values those take ([`assembler::ImplicitIt`], [`assembler::DebugCompression`]),
//!   and [`output::Format`].
//! * [`arch::lookup`], [`arch::available`], [`arch::default_arch`], and the
//!   [`arch::Architecture`] trait as far as it describes a target: its name
//!   and aliases, byte order, pointer width, ELF machine, default dialect and
//!   accepted syntaxes. Its other methods are how the core drives a backend,
//!   and they are hidden, along with the types only they use.
//! * [`section::SectionId`].
//! * The object writers: [`output::elf::build`], [`output::coff::build`],
//!   [`output::macho::build`], [`output::vobj::build`], [`output::o65::build`],
//!   [`output::raw::build`] and [`output::ihex::build`].
// The `link` bullet names items that only exist behind the feature, so it
// is written as a conditional doc attribute rather than as `//!` lines: a
// `cargo doc --no-default-features` would otherwise report links to a
// module that is not there.
#![cfg_attr(
    feature = "link",
    doc = "* With the `link` feature, which is in the default set:",
    doc = "  [`link::link`], [`link::supports`], [`link::Options`] with its",
    doc = "  `with_*` builders, [`link::Kind`], [`output::LinkImage`] and [`link::Error`]."
)]
//! * Diagnostics: [`diag::DiagBag`], [`diag::Diagnostic`],
//!   [`diag::Severity`] and [`diag::DiagBag::render`], with
//!   [`source::SourceMap`] and [`source::Span`] as far as rendering needs
//!   them.
//! * [`lexer::Dialect`].
//!
//! Anything reachable but marked `Not API.`, and anything hidden from these
//! docs, is not covered: it exists because the crate is split into modules,
//! or because rsasm's own integration tests are separate crates that have to
//! reach it.
//!
//! # Stability
//!
//! A compatible release may add to anything listed above:
//!
//! * Structs, enums and enum variants with named fields are
//!   `#[non_exhaustive]`, so they can gain fields and variants. Build
//!   [`assembler::Options`] with its constructors rather than with a struct
//!   literal, end a `match` with `_` and a field pattern with `..`.
//!   [`section::SectionId`], a plain index, and `arch::SparcMemoryModel`,
//!   whose three models the SPARC V9 ABI fixes, are exhaustive on purpose.
//! * [`arch::Architecture`] is sealed: only this crate's backends implement
//!   it, and it can gain methods.
//! * [`assembler::Assembler`] is `Send`, so it can be built on one thread and
//!   run on another. It is not `Sync`, because backends keep caches in cells.
//!   `tests/api.rs` in the repository asserts this and the other traits
//!   callers may rely on.
//!
//! No dependency is part of the API: the qld linker behind the `link` and
//! `compression` features appears in no public signature, so upgrading it
//! does not break callers. Enabling a cargo feature only adds items.

pub mod arch;
pub mod assembler;
pub(crate) mod codeview;
pub(crate) mod coff;
pub(crate) mod cursor;
pub mod diag;
pub(crate) mod dialect;
pub(crate) mod dialect_cc;
pub(crate) mod directives;
pub(crate) mod dwarf;
pub(crate) mod elf_symbols;
pub(crate) mod expr;
pub(crate) mod float;
pub(crate) mod intern;
pub(crate) mod layout;
pub mod lexer;
#[cfg(feature = "link")]
pub mod link;
pub(crate) mod literals;
pub(crate) mod macros;
pub(crate) mod mapping;
pub(crate) mod nasm;
pub mod output;
pub(crate) mod parser;
pub(crate) mod reloc;
pub mod section;
pub mod source;
pub(crate) mod subsections;
// Not API: the integration tests read the symbol table through it.
#[doc(hidden)]
pub mod symbol;
