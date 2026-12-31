//! The traits rsasm's public types promise, checked at compile time.
//!
//! An auto trait is lost silently: one `Rc` in a private field of a backend
//! is enough to take `Send` away from every caller. Each line here is a
//! promise, so removing one is a breaking change.

use rsasm::arch::{
    self, ArchState, Architecture, CommentSyntax, CpuOption, Endian, Syntax, TargetFlag,
};
use rsasm::assembler::{Assembler, DebugCompression, ImplicitIt, Options, Relocation};
use rsasm::diag::{DiagBag, Diagnostic, Severity, SubDiag};
use rsasm::lexer::Dialect;
use rsasm::output::{Format, OutputError};
use rsasm::section::{
    Fixup, FixupKind, Fragment, Section, SectionFlags, SectionId, SectionKind, Variant,
};
use rsasm::source::{FileId, LineCol, SourceFile, SourceMap, Span};
use rsasm::symbol::{Binding, SymType, Symbol, SymbolId, SymbolTable, SymbolValue, Visibility};
use std::fmt::Debug;
use std::hash::Hash;

const fn send<T: Send + ?Sized>() {}
const fn send_sync<T: Send + Sync + Unpin>() {}
const fn clone<T: Clone>() {}
const fn default<T: Default>() {}
const fn hash<T: Hash + Eq>() {}
const fn ord<T: Ord>() {}
const fn error<T: std::error::Error + Send + Sync + 'static>() {}
/// A small value: compared, copied and printed freely.
const fn value<T: Copy + Eq + Debug + Send + Sync + Unpin + 'static>() {}

const _: () = {
    // Moved to a worker thread, but not shared between threads.
    send::<Assembler>();
    send::<dyn Architecture>();
    send::<Box<dyn Architecture>>();

    send_sync::<Options>();
    send_sync::<Relocation>();
    send_sync::<TargetFlag>();
    send_sync::<ArchState>();
    send_sync::<CommentSyntax>();
    send_sync::<DiagBag>();
    send_sync::<Diagnostic>();
    send_sync::<SubDiag>();
    send_sync::<SourceMap>();
    send_sync::<SourceFile>();
    send_sync::<Section>();
    send_sync::<Fragment>();
    send_sync::<Variant>();
    send_sync::<Fixup>();
    send_sync::<FixupKind>();
    send_sync::<SymbolTable>();
    send_sync::<Symbol>();
    send_sync::<SymbolValue>();

    error::<OutputError>();

    clone::<Options>();
    clone::<TargetFlag>();
    clone::<Diagnostic>();
    clone::<SubDiag>();

    default::<Options>();
    default::<DiagBag>();
    default::<SourceMap>();
    default::<Dialect>();
    default::<ImplicitIt>();
    default::<DebugCompression>();
    default::<Span>();
    default::<SectionFlags>();
    default::<SymType>();
    default::<Visibility>();

    value::<Endian>();
    value::<Syntax>();
    value::<CpuOption>();
    value::<ImplicitIt>();
    value::<DebugCompression>();
    value::<Severity>();
    value::<Dialect>();
    value::<Format>();
    value::<SectionId>();
    value::<SectionKind>();
    value::<SectionFlags>();
    value::<FileId>();
    value::<Span>();
    value::<LineCol>();
    value::<SymbolId>();
    value::<Binding>();
    value::<SymType>();
    value::<Visibility>();

    hash::<SectionId>();
    hash::<SymbolId>();
    hash::<FileId>();
    hash::<Span>();
    ord::<Severity>();
    ord::<SectionId>();
    ord::<SymbolId>();
};

#[cfg(feature = "avr")]
const _: () = {
    clone::<arch::AvrFlag>();
    send_sync::<arch::AvrFlag>();
};

#[cfg(feature = "msp430")]
const _: () = {
    clone::<arch::Msp430Flag>();
    send_sync::<arch::Msp430Flag>();
    value::<arch::Msp430Cpu>();
    value::<arch::Msp430Errata>();
};

#[cfg(feature = "rx")]
const _: () = {
    clone::<arch::RxFlag>();
    send_sync::<arch::RxFlag>();
};

#[cfg(feature = "sparc")]
const _: () = value::<arch::SparcMemoryModel>();

#[cfg(feature = "link")]
const _: () = {
    use rsasm::link;
    send_sync::<link::Options>();
    clone::<link::Options>();
    default::<link::Options>();
    value::<link::Kind>();
    default::<link::Kind>();
    error::<link::Error>();
    clone::<link::Error>();
};

/// Every backend that is compiled in really can finish on another thread.
#[test]
fn assembles_on_another_thread() {
    for name in arch::available() {
        let mut asm = Assembler::new(arch::lookup(name).unwrap(), Options::new());
        asm.assemble_str("a.s", "");
        let ok = std::thread::spawn(move || asm.finish()).join().unwrap();
        assert!(ok, "{name}");
    }
}
