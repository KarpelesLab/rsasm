//! Built-in assembler directives.
//!
//! Anything the table here does not claim is offered to the current
//! architecture backend, which is how `.code64` and `.intel_syntax` are
//! handled without the core knowing about x86.

mod absolute;
pub(crate) mod elf;
mod numbers;
#[cfg(feature = "powerpc")]
mod powerpc;
pub(crate) mod reloc;

use crate::float::Format as Float;

use crate::assembler::{Assembler, Cond, Location};
use crate::cursor::Cursor;
use crate::expr::ExprRef;
use crate::intern::Name;
use crate::lexer::{Dialect, Punct, TokKind};
use crate::parser::Statement;
use crate::section::{FragKind, Fragment, SectionFlags, SectionKind};
use crate::source::Span;
use crate::symbol::{Binding, SymType, SymbolValue, Visibility};
use std::path::PathBuf;

/// The same openers must nest inside an inactive branch as in live code.
pub(crate) fn opens_conditional(name: &str) -> bool {
    matches!(
        name,
        ".if"
            | ".ifeq"
            | ".ifne"
            | ".ifgt"
            | ".ifge"
            | ".iflt"
            | ".ifle"
            | ".ifdef"
            | ".ifndef"
            | ".ifnotdef"
            | ".ifb"
            | ".ifnb"
            | ".ifc"
            | ".ifnc"
            | ".ifeqs"
            | ".ifnes"
    )
}

/// `.ifc` compares literal spelling. The second operand can itself
/// include commas. Only single quotes delimit text in this form.
fn split_ifc(args: &str) -> Option<(&str, &str)> {
    fn quoted(text: &str) -> Option<(&str, &str)> {
        let body = text.strip_prefix('\'')?;
        let mut rest = body;
        loop {
            let (before, after) = rest.split_once('\'')?;
            if let Some(tail) = after.strip_prefix('\'') {
                rest = tail;
            } else {
                let end = body.len() - rest.len() + before.len();
                return Some((&body[..end], after.trim_start()));
            }
        }
    }
    let (left, right) = if args.starts_with('\'') {
        let (left, tail) = quoted(args)?;
        (left, tail.strip_prefix(',')?)
    } else {
        let (left, right) = args.split_once(',')?;
        (left.trim_end(), right)
    };
    let right = right.trim_start();
    let right = if right.starts_with('\'') {
        let (right, tail) = quoted(right)?;
        if !tail.is_empty() {
            return None;
        }
        right
    } else {
        right
    };
    Some((left, right))
}

impl Assembler {
    pub(crate) fn directive(&mut self, stmt: &Statement, name: Name) {
        // GNU names are already in the built-in table. Vendor aliases
        // are the only reason to inspect the spelling here too.
        if self.options.dialect == Dialect::Gas {
            self.builtin_directive(stmt, name);
            return;
        }
        let text = self.interner.get(name).to_string();

        #[cfg(feature = "retro")]
        if self.options.dialect == Dialect::Macro11 && self.macro11_directive(stmt, &text) {
            return;
        }

        // Renesas's newer assemblers dot their directives (`.DB`, `.CSEG`).
        // Those are the vendor table's words, and take priority over a GNU as
        // directive of the same name, which would read their arguments wrongly.
        //
        // `.section` is the one word where that goes the other way. Neither
        // Motorola reference reads a dotted directive at all — GNU as `--mri`
        // calls it an unknown operator and vasm an unknown mnemonic — so the
        // dot can only be GNU as's own spelling, whose flag string and type
        // (`.section .tbss,"awT",@nobits`) the vendor `SECTION` would refuse.
        if matches!(self.options.dialect, Dialect::Motorola | Dialect::Renesas)
            && let Some(bare) = text.strip_prefix('.')
            && let Some(alias) = crate::dialect::lookup(self.options.dialect, bare)
            && !matches!(
                alias,
                crate::dialect::Alias::Gas(_) | crate::dialect::Alias::MotorolaSection
            )
        {
            self.run_alias(stmt, alias);
            return;
        }
        // In the 8-bit dialect a dotted word is ca65's, whose meaning can
        // differ from the GNU as directive of the same name (`.org`).
        if let Some(bare) = text.strip_prefix('.')
            && let Some(alias) = crate::dialect::lookup_dotted(self.options.dialect, bare)
        {
            self.run_alias(stmt, alias);
            return;
        }
        // CC-RL, CC-RH and CC-RX have tables of their own; the `$` control
        // instructions of the first two keep the `$` in their name.
        if self.options.dialect.renesas_cc()
            && let Some(alias) = crate::dialect::lookup(
                self.options.dialect,
                text.strip_prefix('.').unwrap_or(&text),
            )
        {
            self.run_alias(stmt, alias);
            return;
        }
        self.builtin_directive(stmt, name);
    }

    /// Runs a directive from the GNU as table, or the backend's.
    pub(crate) fn builtin_directive(&mut self, stmt: &Statement, name: Name) {
        let text = self.interner.get(name).to_string();
        let span = stmt.span;
        let mut cur = stmt.arg_cursor();

        // A Mach-O object has directives of its own, and gives some of the
        // common ones another meaning.
        if self.options.format == crate::output::Format::MachO
            && self.macho_directive(&text, &mut cur, span)
        {
            self.expect_end(&mut cur);
            return;
        }

        let handled = match text.as_str() {
            // ---- COFF ------------------------------------------------------
            // First, because `.type` means one thing on its own and another
            // between `.def` and `.endef`.
            _ if crate::coff::is_directive(&text)
                || (self.coff.in_def() && crate::coff::is_def_field(&text)) =>
            {
                self.coff_directive(&text, &mut cur, span)
            }

            ".addrsig" | ".addrsig_sym"
                if matches!(
                    self.options.format,
                    crate::output::Format::Elf | crate::output::Format::Coff
                ) =>
            {
                if text == ".addrsig" {
                    self.addrsig.emit = true;
                } else if let Some((name, at)) = self.expect_name(&mut cur) {
                    self.addrsig.symbols.push(self.symbols.intern(name, at));
                }
                true
            }

            // ---- sections -------------------------------------------------
            ".text" | ".data" | ".bss" | ".rodata" => {
                let id = self.standard_section(&text);
                self.section_mut(id).explicit = true;
                let number = if !cur.at_end() && self.options.dialect == Dialect::Gas {
                    self.subsection_number(&mut cur)
                } else {
                    0
                };
                self.set_subsection(id, number);
                true
            }
            ".subsection" if self.options.dialect == Dialect::Gas => {
                let number = self.subsection_number(&mut cur);
                if self.in_absolute {
                    // All absolute subsections share one location counter.
                    self.set_location(Location::Absolute);
                } else {
                    self.set_subsection(self.cur, number);
                }
                true
            }
            ".struct" | ".offset" if self.options.dialect == Dialect::Gas => {
                self.dir_struct(&mut cur, &text, span);
                true
            }
            ".section" => self.dir_section(&mut cur, span, false),
            ".pushsection" => self.dir_section(&mut cur, span, true),
            ".reloc" if self.options.dialect == Dialect::Gas => {
                self.dir_reloc(&mut cur, span);
                true
            }
            ".attach_to_group" if self.in_absolute => {
                self.diags
                    .error(span, "the absolute section cannot belong to a group");
                return;
            }
            ".attach_to_group" if self.options.format == crate::output::Format::Elf => {
                self.attach_to_group(&mut cur, span)
            }
            ".popsection" => {
                match self.pop_section() {
                    Some(location) => self.change_location(location),
                    // GNU as warns and carries on, which keeps a file that
                    // pops one section too many assembling.
                    None => self
                        .diags
                        .warning(span, "`.popsection` without a matching `.pushsection`"),
                }
                true
            }
            ".previous" => {
                self.swap_previous();
                true
            }

            #[cfg(feature = "sparc")]
            ".register" if matches!(self.arch.elf_machine(), 2 | 43) => {
                self.dir_sparc_register(&mut cur, span);
                true
            }
            #[cfg(feature = "powerpc")]
            ".abiversion" | ".localentry" if self.ppc_byte_string() => {
                self.ppc_abi(&mut cur, span, text == ".localentry")
            }
            #[cfg(feature = "powerpc")]
            ".tc" if self.ppc_byte_string() => self.ppc_tc(&mut cur, span),

            // ---- data -----------------------------------------------------
            // Only a leading quoted argument triggers the PowerPC string
            // form. Later strings and parenthesized names are expressions.
            ".byte" if self.ppc_byte_string() && matches!(cur.peek().kind, TokKind::Str(_)) => {
                let mut first = Cursor::new(&cur.rest()[..1]);
                cur.advance();
                self.dir_ascii(&mut first, 1, false, span)
            }
            // The `.Nbyte` spellings are never aligned, even on a target whose
            // other data directives are; see `Architecture::aligns_data`.
            ".byte" => self.dir_data(&mut cur, 1, span, false, &text),
            // `.value` is x86's spelling, which GCC writes in debug sections.
            ".short" | ".hword" | ".half" | ".value" => {
                self.dir_data(&mut cur, 2, span, true, &text)
            }
            ".2byte" => self.dir_data(&mut cur, 2, span, false, &text),
            // `.word` is the one data directive whose width depends on the
            // target, so it asks the backend rather than assuming x86.
            ".word" => {
                let w = self.arch.word_bytes();
                self.dir_data(&mut cur, w, span, true, &text)
            }
            // `.3byte` is the RL78 and RX ports' 24-bit address; like
            // `.dword` below, it means nothing else anywhere.
            ".3byte" => self.dir_data(&mut cur, 3, span, false, &text),
            ".int" | ".long" => self.dir_data(&mut cur, 4, span, true, &text),
            ".4byte" => self.dir_data(&mut cur, 4, span, false, &text),
            // `.dword` (MIPS, RISC-V) and `.xword` (AArch64, SPARC V9) both
            // mean eight bytes; accepting them everywhere is harmless, since
            // neither has a different meaning on any other target.
            ".quad" => self.dir_data(&mut cur, 8, span, true, &text),
            ".8byte" | ".dword" | ".xword" => self.dir_data(&mut cur, 8, span, false, &text),
            ".octa" if self.in_absolute => self.absolute_fields(&mut cur, 16, span, false, &text),
            ".octa" => self.numeric_literals(&mut cur, span, None),
            ".float" | ".single" | ".dc.s" => {
                self.numeric_literals(&mut cur, span, Some(Float::Single))
            }
            ".double" | ".dc.d" => self.numeric_literals(&mut cur, span, Some(Float::Double)),
            ".tfloat" if matches!(self.arch.elf_machine(), 3 | 62) => {
                self.numeric_literals(&mut cur, span, Some(Float::Extended))
            }
            ".dc.x" if self.gas_extended_float() => {
                self.numeric_literals(&mut cur, span, Some(Float::Extended))
            }
            ".hfloat" => self.numeric_literals(&mut cur, span, Some(Float::Half)),
            ".bfloat16" => self.numeric_literals(&mut cur, span, Some(Float::BFloat16)),
            ".dc.a" => {
                let width = self.target().gas_address_bytes();
                self.dir_data(&mut cur, width, span, false, &text)
            }
            // SPARC and SuperH share .uaword but disagree about its width.
            ".uahalf" | ".uaword" | ".uaxword"
                if matches!(self.arch.name(), "sparc" | "sparcv9") =>
            {
                let size = match text.as_ref() {
                    ".uahalf" => 2,
                    ".uaword" => 4,
                    _ => 8,
                };
                self.dir_data(&mut cur, size, span, false, &text)
            }
            ".uaword" if self.arch.aligns_data() => self.dir_data(&mut cur, 2, span, false, &text),
            ".ualong" if self.arch.aligns_data() => self.dir_data(&mut cur, 4, span, false, &text),
            ".uaquad" if self.arch.aligns_data() => self.dir_data(&mut cur, 8, span, false, &text),
            // The Motorola data directives, which GNU as's own table gives
            // every target: `.dc` writes values, `.dcb` and `.ds` repeat
            // a fill, defaulting to zero. They are `cons` and `s_space`
            // under another name, so `.dc.w` aligns exactly where `.short`
            // does and the other two align nothing. The undotted spellings
            // the Motorola dialect reads are in [`crate::dialect`], which
            // aligns them the way Devpac and GNU as `--mri` do; a dotted one
            // in that dialect still goes there.
            ".dc" | ".dc.b" | ".dc.w" | ".dc.l" => {
                let w = motorola_width(&text);
                self.dir_data(&mut cur, w, span, w > 1, &text)
            }
            ".ds" | ".ds.b" | ".ds.w" | ".ds.l" | ".ds.s" | ".ds.d" | ".ds.x" | ".ds.p" => {
                let width = match text.as_str() {
                    // The Z80 backend registers `.ds` as a spelling of `defs`.
                    ".ds"
                        if self.options.dialect == Dialect::Gas
                            && self.arch.elf_machine() == 220 =>
                    {
                        1
                    }
                    ".ds.s" => 4,
                    ".ds.d" => 8,
                    ".ds.x" | ".ds.p" => self.extended_storage_width(),
                    _ => motorola_width(&text),
                };
                if self.in_absolute {
                    self.absolute_space(&mut cur, width, span);
                } else if self.options.dialect == Dialect::Gas
                    && cur.rest().iter().any(|t| t.is_punct(Punct::Comma))
                {
                    self.gas_repeat_data(&mut cur, span, width, None);
                } else {
                    self.alias_space(&mut cur, width, span);
                }
                true
            }
            ".dcb" | ".dcb.b" | ".dcb.w" | ".dcb.l" => {
                let width = motorola_width(&text);
                if self.in_absolute {
                    self.absolute_space(&mut cur, width, span);
                } else if self.options.dialect == Dialect::Gas {
                    self.gas_repeat_data(&mut cur, span, width, None);
                } else {
                    self.alias_fill(&mut cur, width, span);
                }
                true
            }
            ".dcb.s" | ".dcb.d" | ".dcb.x" if self.options.dialect == Dialect::Gas => {
                let (width, format) = match text.as_str() {
                    ".dcb.s" => (4, Float::Single),
                    ".dcb.d" => (8, Float::Double),
                    _ => (self.extended_storage_width(), Float::Extended),
                };
                self.gas_repeat_data(&mut cur, span, width, Some(format));
                true
            }
            ".ascii" => self.dir_ascii(&mut cur, 1, false, span),
            ".base64" => self.dir_base64(&mut cur, span),
            ".asciz" | ".string" | ".asciiz" | ".string8" => {
                self.dir_ascii(&mut cur, 1, true, span)
            }
            ".string16" => self.dir_ascii(&mut cur, 2, true, span),
            ".string32" => self.dir_ascii(&mut cur, 4, true, span),
            ".string64" => self.dir_ascii(&mut cur, 8, true, span),
            ".sleb128" => self.dir_leb(&mut cur, true, span),
            ".uleb128" => self.dir_leb(&mut cur, false, span),
            ".zero" | ".space" | ".skip" => self.dir_space(&mut cur, span),
            ".nop" if self.options.dialect == Dialect::Gas => {
                let n = if cur.at_end() {
                    Some(1)
                } else {
                    self.parse_expr(&mut cur)
                        .and_then(|e| self.eval_absolute(e, "`.nop` size"))
                };
                if let Some(n) = n {
                    if n > 1 << 28 {
                        self.diags
                            .error(span, "`.nop` would emit more than 256 MiB");
                    } else {
                        self.emit_nop(n.max(1) as usize, span);
                    }
                }
                true
            }
            ".fill" => self.dir_fill(&mut cur, span),
            ".incbin" => self.dir_incbin(&mut cur, span),

            // ---- layout ---------------------------------------------------
            ".align" if self.in_absolute && self.arch.elf_machine() == 8 => {
                self.mips_absolute_align(&mut cur, span);
                true
            }
            ".align" => {
                let log2 = self.arch.align_is_log2();
                self.dir_align(&mut cur, span, log2)
            }
            ".balign" => self.dir_align(&mut cur, span, false),
            ".p2align" => self.dir_align(&mut cur, span, true),
            ".balignw" | ".p2alignw" | ".balignl" | ".p2alignl" => {
                let width = if text.ends_with('w') { 2 } else { 4 };
                self.align_with_fill(&mut cur, span, text.starts_with(".p2"), width)
            }
            ".org" => {
                if let Some(e) = self.parse_expr(&mut cur) {
                    let fill = self.optional_byte(&mut cur, 0);
                    self.emit_org(e, fill, span);
                }
                true
            }

            // ---- symbols --------------------------------------------------
            ".globl" | ".global" => self.dir_binding(&mut cur, Binding::Global, span),
            ".weak" => self.dir_binding(&mut cur, Binding::Weak, span),
            ".weakref" if self.options.format == crate::output::Format::Elf => {
                self.dir_weakref(&mut cur);
                true
            }
            ".symver" if self.options.format == crate::output::Format::Elf => {
                self.dir_symver(&mut cur);
                true
            }
            ".local" => self.dir_binding(&mut cur, Binding::Local, span),
            ".hidden" => self.dir_visibility(&mut cur, Visibility::Hidden, span),
            ".protected" => self.dir_visibility(&mut cur, Visibility::Protected, span),
            ".internal" => self.dir_visibility(&mut cur, Visibility::Internal, span),
            // `.set word` with nothing after it is not an assignment: MIPS
            // uses it for assembler options (`.set noreorder`). Only `.set`
            // has that second meaning, so the other spellings go straight
            // to the assignment.
            ".set" if Self::is_set_option(&cur) => false,
            // MIPS also accepts `.set arch=...`, `.set fp=...` and
            // extension names containing dashes. Assignments need a comma.
            ".set"
                if self.arch.elf_machine() == 8
                    && cur
                        .rest()
                        .get(1)
                        .is_some_and(|t| t.is_punct(Punct::Eq) || t.is_punct(Punct::Minus)) =>
            {
                false
            }
            ".eqv" if self.options.dialect == Dialect::Gas => {
                if let Some((name, at)) = self.expect_name(&mut cur) {
                    if cur.eat_punct(Punct::Comma).is_some() {
                        self.define_eqv(name, at, &mut cur);
                    } else {
                        self.diags.error(span, "expected `,` after the symbol name");
                    }
                }
                true
            }
            ".set" | ".equ" | ".equiv" => self.dir_set(&mut cur, span, text == ".equiv", 0),
            ".size" => self.dir_size(&mut cur, span),
            ".type" => self.dir_type(&mut cur, span),
            ".comm" | ".lcomm" => self.dir_comm(&mut cur, span, &text),
            ".common" | ".tls_common" if self.options.format == crate::output::Format::Elf => {
                self.dir_comm(&mut cur, span, &text)
            }
            ".largecomm"
                if self.options.format == crate::output::Format::Elf
                    && matches!(self.target().elf_machine(), 3 | 62) =>
            {
                if self.target().elf_machine() == 62 && self.arch_state.bits == 64 {
                    self.dir_comm(&mut cur, span, &text)
                } else {
                    self.diags
                        .warning(span, "`.largecomm` requires 64-bit x86 code, using `.comm`");
                    self.dir_comm(&mut cur, span, ".comm")
                }
            }

            // ---- conditionals ---------------------------------------------
            name if opens_conditional(name) => self.dir_if(&mut cur, name, span),
            ".elseif" | ".elif" => self.dir_elseif(&mut cur, span),
            ".else" | ".elsec" => {
                self.dir_else(span);
                true
            }
            ".endif" | ".endc" => {
                if self.pop_cond().is_none() {
                    self.diags.error(span, "`.endif` without a matching `.if`");
                }
                true
            }

            // ---- diagnostics ----------------------------------------------
            #[cfg(feature = "mips")]
            ".ent" | ".aent" | ".frame" | ".mask" | ".fmask" | ".end" | ".insn"
                if self.options.dialect == Dialect::Gas && self.arch.elf_machine() == 8 =>
            {
                if self.mips_procedure(&text, &mut cur, span).is_none() {
                    cur.set_pos(cur.all().len());
                }
                true
            }
            ".end" | ".abort" if self.options.dialect == Dialect::Gas => {
                if text == ".abort" {
                    self.aborted = true;
                    self.diags.error(span, "assembly stopped by .abort");
                }
                self.end_of_source = true;
                cur.set_pos(cur.all().len());
                true
            }
            ".print" if self.options.dialect == Dialect::Gas => {
                if let Some(index) = self.expect_c_string(&mut cur) {
                    self.print_output.extend_from_slice(self.pool.get(index));
                    self.print_output.push(b'\n');
                }
                true
            }
            ".fail" if self.options.dialect == Dialect::Gas => {
                if let Some(e) = self.parse_expr(&mut cur)
                    && let Some(value) = self.eval_absolute(e, "`.fail` value")
                {
                    let message = format!(".fail {value} encountered");
                    if value < 500 {
                        self.diags.error(span, message);
                    } else {
                        self.diags.warning(span, message);
                    }
                }
                true
            }
            ".errif" | ".warnif" if self.options.dialect == Dialect::Gas => {
                if let Some(expr) = self.parse_expr(&mut cur) {
                    self.deferred_diags.push((expr, span, text == ".errif"));
                }
                true
            }
            ".err" if self.options.dialect == Dialect::Gas => {
                self.diags.error(span, ".err encountered");
                true
            }
            ".error" | ".err" | ".warning" => {
                let msg = if self.options.dialect != Dialect::Gas {
                    self.optional_string(&mut cur)
                        .unwrap_or_else(|| format!("{text} directive"))
                } else if cur.at_end() {
                    format!("{text} directive invoked in source file")
                } else if let Some(index) = self.expect_c_string(&mut cur) {
                    String::from_utf8_lossy(self.pool.get(index)).into_owned()
                } else {
                    return;
                };
                if text == ".warning" {
                    self.diags.warning(span, msg);
                } else {
                    self.diags.error(span, msg);
                }
                true
            }

            // ---- macros ---------------------------------------------------
            // `.macro`, `.endm`, `.exitm`, `.rept`, `.irp`, `.irpc` and
            // `.endr` never reach here: the statement walker intercepts them
            // because they consume the statements that follow. Only `.purgem`
            // and the alternate syntax switches reach this table.
            ".purgem" => self.dir_purgem(&mut cur),
            ".altmacro" | ".noaltmacro" if self.options.dialect == Dialect::Gas => {
                self.altmacro = text == ".altmacro";
                true
            }

            // ---- files and configuration ----------------------------------
            ".include" => self.dir_include(&mut cur, span),
            #[cfg(any(feature = "aarch64", feature = "arm"))]
            ".unreq" if matches!(self.arch.name(), "arm" | "thumb" | "aarch64") => {
                self.arm_unreq(span, cur.rest());
                return;
            }
            ".arch" | ".cpu" => self.dir_arch(&mut cur, span, text == ".cpu"),
            // ---- debugging information ------------------------------------
            // ELF and COFF each have a file symbol. The numbered form
            // belongs to DWARF on every object format.
            ".file"
                if self.options.format == crate::output::Format::Elf
                    && !Self::is_numbered_file(&cur) =>
            {
                self.dir_elf_file(&mut cur);
                true
            }
            ".file" if self.options.format.is_coff() && !Self::is_numbered_file(&cur) => {
                if let Some(s) = self.expect_string(&mut cur, "a file name") {
                    let name = String::from_utf8_lossy(&s).into_owned();
                    self.coff.files.push(name);
                }
                true
            }
            ".file" => {
                self.dir_dwarf_file(&mut cur, span);
                true
            }
            ".loc" => {
                self.dir_loc(&mut cur, span);
                true
            }
            ".loc_mark_labels" => {
                self.dir_loc_mark_labels(&mut cur, span);
                true
            }
            _ if text.starts_with(".cfi_") => self.dir_cfi(&text, &mut cur, span),
            // RISC-V .insn produces an instruction, including normal
            // branch relaxation, instruction alignment and DWARF rows.
            #[cfg(feature = "riscv")]
            ".insn" if matches!(self.arch.name(), "riscv32" | "riscv64") => {
                self.instruction_tokens(cur.rest(), name, span, span);
                return;
            }

            // ---- build attributes -----------------------------------------
            // Every ELF target has this one: the vendor-neutral attributes,
            // which on PowerPC record the floating-point and vector ABIs a
            // linker refuses to mix. A target's own directive
            // (`.eabi_attribute`, `.attribute`) is the backend's.
            // MSP430 validates GNU data-region attributes against the model
            // selected on the command line, then emits its own attributes.
            ".gnu_attribute" => {
                if self.arch_directive(stmt, &text) {
                    return;
                }
                self.dir_gnu_attribute(&mut cur, span)
            }

            ".ident" if self.options.format == crate::output::Format::Elf => {
                self.dir_elf_ident(&mut cur, span);
                true
            }
            ".version" if self.options.format == crate::output::Format::Elf => {
                self.dir_elf_version(&mut cur, span);
                true
            }
            // GAS ignores .extern. Undefined references are already external,
            // and an unused declaration must not create a symbol.
            ".extern" | ".ident" | ".version" | ".line" => {
                cur.set_pos(cur.all().len());
                true
            }
            // A target may spell `.set` again to put a mark of its own on the
            // alias; see `Architecture::alias_directive`. It comes last so
            // that no backend can take a name this table already uses.
            _ => match self.arch.alias_directive(&text) {
                Some(flags) => self.dir_set(&mut cur, span, false, flags),
                None => false,
            },
        };

        if handled {
            self.expect_end(&mut cur);
            return;
        }

        // Give the architecture a chance before reporting it unknown.
        if self.arch_directive(stmt, &text) {
            return;
        }

        if text == ".set" {
            let opt = match stmt.arg_cursor().rest().first().map(|t| t.kind) {
                Some(TokKind::Ident(n)) => self.interner.get(n).to_string(),
                _ => String::new(),
            };
            self.diags.emit(
                crate::diag::Diagnostic::error(
                    span,
                    format!(
                        "`.set {opt}` is not an option the `{}` backend understands",
                        self.arch.name()
                    ),
                )
                .with_help("to define a symbol, write `.set name, value`"),
            );
            return;
        }
        // A GNU as directive in the first column of Motorola source is a
        // label, so the word after it becomes the statement and the message
        // names that word rather than the line. GNU as `--mri` and vasm read
        // the same line the same way, so the cure is to indent it or to ask
        // for GNU syntax, and saying so beats leaving the reader to guess.
        if self.options.dialect == Dialect::Motorola
            && let Some(crate::parser::LabelDef::Named(label, _)) = stmt.labels.first()
            && let first = self.interner.get(*label).to_string()
            && first.starts_with('.')
        {
            self.diags.emit(
                crate::diag::Diagnostic::error(span, format!("unknown directive `{text}`"))
                    .with_help(format!(
                        "`{first}` in the first column is a label in Motorola syntax; \
                         indent it, or assemble with `-d gas`"
                    )),
            );
            return;
        }
        // A macro name can begin with a dot. Native directives take
        // precedence over a macro of the same name.
        if self.options.dialect == Dialect::Gas && self.try_expand_macro(stmt, name, span) {
            return;
        }
        self.diags
            .error(span, format!("unknown directive `{text}`"));
    }

    /// Offers a directive to the architecture backend. Returns whether the
    /// backend claimed it.
    pub(crate) fn arch_directive(&mut self, stmt: &Statement, text: &str) -> bool {
        let args = &stmt.toks[stmt.args.min(stmt.toks.len())..];
        self.arch_directive_tokens(text, args, stmt.span)
    }

    /// [`Assembler::arch_directive`], for arguments that are not a statement's.
    pub(crate) fn arch_directive_tokens(
        &mut self,
        text: &str,
        args: &[crate::lexer::Token],
        span: Span,
    ) -> bool {
        let mut cur = Cursor::new(args);
        let (arch, mut cx) = self.arch_context();
        if arch.directive(&mut cx, text, &mut cur) {
            let requests = std::mem::take(&mut cx.requests);
            self.run_requests(requests, span);
            self.expect_end(&mut cur);
            return true;
        }
        false
    }

    // ---- helpers ----------------------------------------------------------

    fn push_frag(&mut self, kind: FragKind, span: Span) {
        self.cur_section().push(Fragment::new(kind, span));
    }

    /// Reads an optional `, expr` trailing byte value.
    fn optional_byte(&mut self, cur: &mut Cursor<'_>, default: u8) -> u8 {
        if cur.eat_punct(Punct::Comma).is_none() {
            return default;
        }
        match self.parse_expr(cur) {
            Some(e) => self
                .eval_absolute(e, "fill value")
                .unwrap_or(default as i64) as u8,
            None => default,
        }
    }

    fn optional_string(&mut self, cur: &mut Cursor<'_>) -> Option<String> {
        let TokKind::Str(i) = cur.peek().kind else {
            return None;
        };
        cur.advance();
        Some(String::from_utf8_lossy(self.pool.get(i)).into_owned())
    }

    /// As in GNU as, these operands are decoded C strings, including
    /// non-UTF-8 bytes but excluding embedded NULs.
    fn expect_c_string(&mut self, cur: &mut Cursor<'_>) -> Option<u32> {
        let token = cur.peek();
        let TokKind::Str(index) = token.kind else {
            self.diags
                .error(token.span, "expected a double-quoted string");
            cur.set_pos(cur.all().len());
            return None;
        };
        cur.advance();
        if self.pool.get(index).contains(&0) {
            self.diags.error(token.span, "string contains a NUL byte");
            cur.set_pos(cur.all().len());
            return None;
        }
        Some(index)
    }

    pub(crate) fn expect_string(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<Vec<u8>> {
        let tok = cur.peek();
        let TokKind::Str(i) = tok.kind else {
            self.diags
                .error(tok.span, format!("expected a string {what}"));
            return None;
        };
        cur.advance();
        Some(self.pool.get(i).to_vec())
    }

    pub(crate) fn expect_name(&mut self, cur: &mut Cursor<'_>) -> Option<(Name, Span)> {
        let tok = cur.peek();
        if let TokKind::Str(i) = tok.kind
            && self.options.dialect == crate::lexer::Dialect::Gas
        {
            cur.advance();
            let name = crate::parser::quoted_name(
                self.pool.get(i),
                tok.span,
                &mut self.interner,
                &mut self.diags,
            )?;
            return Some((name, tok.span));
        }
        match tok.ident() {
            Some(n) => {
                cur.advance();
                Some((n, tok.span))
            }
            None => {
                self.diags.error(tok.span, "expected a symbol name");
                None
            }
        }
    }

    // ---- data -------------------------------------------------------------

    pub(crate) fn ppc_byte_string(&self) -> bool {
        self.options.dialect == Dialect::Gas && matches!(self.arch.elf_machine(), 20 | 21)
    }

    /// A data directive of `size`-byte values. `aligned` marks the ones that
    /// start on their own boundary where the target asks for that.
    fn dir_data(
        &mut self,
        cur: &mut Cursor<'_>,
        size: u8,
        span: Span,
        aligned: bool,
        directive: &str,
    ) -> bool {
        if cur.at_end() {
            return true;
        }
        if self.in_absolute {
            return self.absolute_fields(cur, size, span, aligned, directive);
        }
        self.map_data();
        if aligned && self.arch.aligns_data() {
            self.align_data(size as u64, span);
        }
        // Literal lists are common in compiler output and generated tables.
        // An expression that mentions the location counter needs a label at
        // each value. Pending line rows and NOBITS also need the full path.
        let plain = self.here_sym.is_none()
            && !self.dwarf.line.pending
            && self.section(self.cur).kind != SectionKind::Nobits;
        loop {
            if plain
                && matches!(
                    cur.peek().kind,
                    TokKind::Int(_) | TokKind::Punct(Punct::Plus | Punct::Minus)
                )
                && self.data_literals(cur, size, span)
            {
                return true;
            }
            let mark = self.exprs.len();
            let e = if self.options.warn_truncate
                && self.options.dialect == Dialect::Gas
                && let Some(wide) = self.truncated_data_literal(cur, size)
            {
                wide
            } else if let Some(e) = self.parse_data_expr(cur, directive) {
                e
            } else {
                return true;
            };
            if self.dwarf.line.pending {
                self.dwarf_data();
            }
            // `.` in each value is the address of that value, not of the
            // statement: `.long a - ., b - .` is two PC-relative values in
            // GNU as and llvm-mc alike.
            if self.here_sym.is_some() {
                self.here_sym = Some(self.anon_label(span));
                self.bind_positional(mark);
            }
            self.emit_value_in(size, e, span, directive);
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    /// Consume a run of integer literals. On any other expression
    /// or a range error, let the usual parser resume at that item. A final
    /// comma needs another value, even if the cursor is now at end of line.
    fn data_literals(&mut self, cur: &mut Cursor<'_>, size: u8, span: Span) -> bool {
        let kind = self.data_field(size);
        let endian = self.arch.endian();
        let width = usize::from(size);
        let gas = self.options.dialect == Dialect::Gas;
        let take = |cur: &mut Cursor<'_>| {
            let [t, rest @ ..] = cur.rest() else {
                return None;
            };
            let (v, rest, consumed) = match t.kind {
                TokKind::Int(v) => (v, rest, 1),
                // A sign is a separate token. Fold it exactly as the
                // expression evaluator would, including i64::MIN.
                TokKind::Punct(sign @ (Punct::Plus | Punct::Minus)) if gas => {
                    let (number, rest) = rest.split_first()?;
                    let TokKind::Int(v) = number.kind else {
                        return None;
                    };
                    let v = if sign == Punct::Minus {
                        v.wrapping_neg()
                    } else {
                        v
                    };
                    (v, rest, 2)
                }
                _ => return None,
            };
            if rest.first().is_some_and(|t| !t.is_punct(Punct::Comma))
                || !kind.fits(i128::from(v as i64))
            {
                return None;
            }
            cur.set_pos(cur.pos() + consumed);
            Some(v)
        };
        let Some(mut value) = take(cur) else {
            return false;
        };
        let bytes = &mut self.cur_section().data_run(span).bytes;
        loop {
            match endian {
                crate::arch::Endian::Little => {
                    bytes.extend_from_slice(&value.to_le_bytes()[..width])
                }
                crate::arch::Endian::Big => {
                    bytes.extend_from_slice(&value.to_be_bytes()[8 - width..])
                }
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                return true;
            }
            let Some(next) = take(cur) else { return false };
            value = next;
        }
    }

    fn data_field(&self, size: u8) -> crate::section::FixupKind {
        if size == 1
            && self.options.dialect == Dialect::EightBit
            && self.arch.intel_word_operators()
        {
            crate::section::FixupKind::intel_byte()
        } else {
            crate::section::FixupKind::data(size)
        }
    }

    /// One value of a data directive. On a target whose relocation modifiers
    /// are written as a call around the whole value (AVR's `.word pm(main)`;
    /// see [`Architecture::expr_modifiers`]) that call is read here, as GNU
    /// as reads it in `avr_parse_cons_expression`: only directly after the
    /// directive or a comma, and only where a `(` follows the name.
    ///
    /// The suffix spelling, ARM's `.word sym(GOT)`, is the expression
    /// parser's, since it binds to one symbol inside a larger expression;
    /// see [`Architecture::data_paren_modifiers`].
    ///
    /// [`Architecture::expr_modifiers`]: crate::arch::Architecture::expr_modifiers
    /// [`Architecture::data_paren_modifiers`]: crate::arch::Architecture::data_paren_modifiers
    ///
    /// AArch64's `%dtprel(sym)` is read here too, in the directives its
    /// GNU as reads it in; see [`Architecture::percent_modifiers`].
    ///
    /// [`Architecture::percent_modifiers`]: crate::arch::Architecture::percent_modifiers
    fn parse_data_expr(&mut self, cur: &mut Cursor<'_>, directive: &str) -> Option<ExprRef> {
        let tok = cur.peek();
        if tok.is_punct(Punct::Percent)
            && cur.nth(2).is_punct(Punct::LParen)
            && let Some(name) = cur.nth(1).ident().and_then(|n| {
                let text = self.interner.get(n);
                self.arch
                    .percent_modifiers(directive)
                    .iter()
                    .find(|m| text == m.strip_prefix('%').unwrap_or(m))
                    .copied()
            })
        {
            cur.advance();
            cur.advance();
            return self.modifier_call(cur, name, tok.span);
        }
        let name = tok.ident().and_then(|n| {
            let text = self.interner.get(n);
            self.arch
                .expr_modifiers()
                .iter()
                .find(|m| text.eq_ignore_ascii_case(m))
                .copied()
        });
        let Some(name) = name.filter(|_| cur.nth(1).is_punct(Punct::LParen)) else {
            return self.parse_expr_with_suffixes(cur, self.arch.data_paren_modifiers());
        };
        cur.advance();
        self.modifier_call(cur, name, tok.span)
    }

    /// The `(expr)` of a modifier written as a call, `pm(main)` or
    /// `%dtprel(sym)`, from its `(` on; `start` is where the call began.
    fn modifier_call(&mut self, cur: &mut Cursor<'_>, name: &str, start: Span) -> Option<ExprRef> {
        let open = cur.advance();
        let inner = self.parse_expr(cur)?;
        let Some(close) = cur.eat_punct(Punct::RParen) else {
            self.diags.emit(
                crate::diag::Diagnostic::error(cur.peek().span, "expected `)`")
                    .with_note(open.span, "to match this `(`"),
            );
            return None;
        };
        let name = self.interner.intern(name);
        let kind = crate::expr::ExprKind::Modifier(name, inner);
        Some(self.exprs.alloc(kind, start.to(close.span)))
    }

    /// Pads to a `size`-byte boundary ahead of data that must start on one,
    /// and remembers the padding so that layout can refuse any it needed; see
    /// [`Architecture::aligns_data`](crate::arch::Architecture::aligns_data).
    fn align_data(&mut self, size: u64, span: Span) {
        let frag = self.cur_section().push(Fragment::new(
            FragKind::Align {
                align: size,
                fill: vec![0],
                max_skip: None,
                pad: 0,
                nop_state: None,
            },
            span,
        ));
        self.align_tests.push((self.cur, frag));
        self.section_mut(self.cur).align = self.section(self.cur).align.max(size);
    }

    /// Emits `size` bytes for `e`, as literal bytes when it already folds to a
    /// constant and as a fixup otherwise.
    pub(crate) fn emit_value(&mut self, size: u8, e: ExprRef, span: Span) {
        self.emit_value_of(size, e, span, None);
    }

    /// Emits `size` bytes for `e` on behalf of the data directive spelled
    /// `directive`, which decides whether a relocation modifier is read there
    /// at all; see [`Architecture::directive_modifiers`].
    ///
    /// [`Architecture::directive_modifiers`]:
    ///     crate::arch::Architecture::directive_modifiers
    pub(crate) fn emit_value_in(&mut self, size: u8, e: ExprRef, span: Span, directive: &str) {
        self.emit_value_of(size, e, span, Some(directive));
    }

    /// The body of both, with `None` for a value no data directive read: an
    /// ARM literal pool's entry, whose modifier the instruction that asked
    /// for the pool has already had read for it.
    fn emit_value_of(&mut self, size: u8, e: ExprRef, span: Span, directive: Option<&str>) {
        // A zero takes space in a section with no contents, in GNU as and
        // llvm-mc alike: Clang writes a zero-initialised AVR global as
        // `.short 0` in `.bss`. Anything else has nowhere to go.
        if self.section(self.cur).kind == SectionKind::Nobits
            && self.eval_ref(e).ok().and_then(|v| v.as_abs()) == Some(0)
        {
            let size = self.exprs.int(size as u64, span);
            let fill = self.exprs.int(0, span);
            self.push_frag(
                FragKind::Space {
                    size,
                    fill,
                    resolved: 0,
                },
                span,
            );
            return;
        }
        if self.check_nobits(span) {
            return;
        }
        self.bind_here_to_item(e);
        let mut reloc = if directive.is_some_and(|d| d.starts_with(".ua")) {
            self.arch.unaligned_data_reloc(size)
        } else {
            self.arch.data_reloc(size, false)
        }
        .unwrap_or(0);
        let mut field_offset = 0;
        let mut kind = self.data_field(size);
        // A modifier the target does not recognise used to fall back to the
        // plain data relocation, so `.long foo@got` quietly became an
        // absolute reference to `foo`. That is a different program, so it is
        // an error instead. The check comes before the constant fold below
        // because a modifier can be wrong for the field's width whatever the
        // value is: AVR has `pm()` for a `.word` and none for a `.byte`.
        if let Some(name) = self.modifier_chain(e) {
            // Even if the labels are a fixed distance apart, `sym@GOT - .`
            // measures from the field to a slot the linker still has to
            // create. Keep the modifier for Mach-O's relocation checks.
            if self.macho_object() {
                let espan = self.exprs.span(e);
                self.cur_section()
                    .emit_fixup(size, e, kind.with_reloc(reloc).linker_only(), espan);
                return;
            }
            if self.options.format == crate::output::Format::Omf {
                let espan = self.exprs.span(e);
                self.cur_section().emit_fixup(size, e, kind, espan);
                return;
            }
            // COFF's own modifiers (`@IMGREL`) are the format's, not the
            // backend's: they name what the field holds, not a relocation
            // number; see `crate::coff::modifier_class`.
            let coff = self
                .options
                .format
                .is_coff()
                .then(|| crate::coff::modifier_class(&name))
                .flatten();
            if let Some(class) = coff {
                let kind = crate::section::FixupKind::data(size)
                    .with_reloc(reloc)
                    .with_class(class);
                let espan = self.exprs.span(e);
                self.cur_section().emit_fixup(size, e, kind, espan);
                return;
            }
            // A backend that reads its modifiers in some data directives and
            // not others answers for the one that read this value; see
            // `Architecture::directive_modifiers`.
            if let Some(dirs) = self.arch.directive_modifiers()
                && let Some(directive) = directive
                && !dirs.contains(&directive)
            {
                let espan = self.exprs.span(e);
                let written = crate::arch::written_modifier(&*self.arch, &name);
                self.diags.error(
                    espan,
                    format!(
                        "the `{}` backend reads no relocation modifier in `{directive}`, so \
                         {written} is not one here",
                        self.arch.name()
                    ),
                );
                return;
            }
            #[cfg(feature = "powerpc")]
            if name == "tocbase" && self.arch.elf_machine() == 21 {
                self.ppc_tocbase(size, e);
                return;
            }
            let width = self.arch.data_modifier_width(&name, size).min(size);
            match self.arch.modifier_reloc(&name, width, false) {
                Some(r) => {
                    reloc = r;
                    if width < size {
                        kind = crate::section::FixupKind::data(width);
                        if self.arch.endian() == crate::arch::Endian::Big {
                            field_offset = size - width;
                        }
                    }
                    // A %name(symbol) data relocation must survive constant
                    // folding until its symbol and addend can be validated.
                    kind.requires_symbol = directive
                        .is_some_and(|d| self.arch.percent_modifiers(d).contains(&name.as_str()));
                    // A thread-local model names a variable, whose offset
                    // only the linker lays out; a number has none. llvm-mc
                    // refuses one, and GNU as refuses it or, for PowerPC,
                    // crashes.
                    if self.options.dialect != crate::lexer::Dialect::Nasm
                        && self.arch.modifier_symbols(&name).tls
                        && self.eval_ref(e).is_ok_and(|v| v.is_absolute())
                    {
                        let espan = self.exprs.span(e);
                        self.diags.error(
                            espan,
                            format!(
                                "`@{name}` names a thread-local variable, so it needs a symbol \
                                 rather than a number"
                            ),
                        );
                        return;
                    }
                    // One that takes part of the value writes the field
                    // itself; the value it takes that part of is what has
                    // to fit.
                    match self.arch.flat_modifier(&name) {
                        crate::arch::FlatModifier::Field { write, unit } => {
                            kind = kind.with_field(63, unit).scatter(write);
                        }
                        crate::arch::FlatModifier::PcRelative
                            if kind.requires_symbol && !self.options.relocatable =>
                        {
                            kind = kind.signed();
                        }
                        _ => {}
                    }
                }
                None => {
                    let espan = self.exprs.span(e);
                    let written = crate::arch::written_modifier(&*self.arch, &name);
                    self.diags.error(
                        espan,
                        format!(
                            "{written} is not a relocation modifier the `{}` backend supports \
                             in a {size}-byte data field",
                            self.arch.name()
                        ),
                    );
                    return;
                }
            }
        }
        // CC-RX changes data order per section. Apply the same byte swap
        // to constants, deferred differences and object relocations.
        #[cfg(feature = "rx")]
        if self.ccrx_big_endian() {
            use crate::arch::rx::reloc;
            match size {
                2 => {
                    kind = kind.scatter(|_, v| u64::from((v as u16).swap_bytes()));
                    reloc = reloc::DIR16_REV;
                }
                4 => {
                    kind = kind.scatter(|_, v| u64::from((v as u32).swap_bytes()));
                    reloc = reloc::DIR32_REV;
                }
                _ => {}
            }
        }
        // Resolve now if it already has a value: a `.set` symbol is a
        // snapshot at each use, so a later redefinition must not reach back
        // and change bytes that were already emitted.
        // In a Mach-O object a difference of labels already a fixed distance
        // apart is a value too; see `Assembler::macho_fixed_difference`.
        // A size is something the file states about a symbol, so a value the
        // expression works out to on its own is not one to read a size from:
        // GNU as calls `5@SIZE`, and `n@SIZE` after `.set n, 7`, invalid
        // expressions. Leaving them to the fixup, which has no symbol to
        // name, is what refuses them.
        if !kind.requires_symbol
            && let Some(v) = self
                .eval_ref(e)
                .ok()
                .and_then(|v| v.as_abs())
                .or_else(|| self.macho_fixed_difference(e))
                .filter(|_| !self.names_size_modifier(e))
        {
            if !kind.fits(v as i128) {
                let espan = self.exprs.span(e);
                // Only constants read by GNU data directives are eligible.
                // Literal pools and modified fields can encode instructions
                // or relocations, even when their expressions are absolute.
                if self.options.warn_truncate
                    && self.options.dialect == Dialect::Gas
                    && directive.is_some()
                    && self.find_modifier(e).is_none()
                {
                    self.truncate_data(espan, size, v as u64, v);
                } else {
                    let msg = if kind.value_align > 1 && v % kind.value_align as i64 != 0 {
                        format!("value {v} is not a multiple of {}", kind.value_align)
                    } else {
                        format!("value {v} does not fit in {size} byte(s)")
                    };
                    self.diags.error(espan, msg);
                    return;
                }
            }
            let endian = self.arch.endian();
            let bytes = &mut self.cur_section().data_run(span).bytes;
            let offset = bytes.len() + usize::from(field_offset);
            bytes.resize(bytes.len() + usize::from(size), 0);
            let field = &mut bytes[offset..offset + usize::from(kind.size)];
            kind.write(endian, field, v);
            return;
        }
        let kind = kind.with_reloc(reloc);
        let espan = self.exprs.span(e);
        self.cur_section()
            .emit_fixup_at(size, field_offset, e, kind, espan);
    }

    fn dir_ascii(
        &mut self,
        cur: &mut Cursor<'_>,
        width: usize,
        terminate: bool,
        span: Span,
    ) -> bool {
        if cur.at_end() {
            return true;
        }
        self.map_data();
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        if self.check_nobits(span) {
            cur.set_pos(cur.all().len());
            return true;
        }
        let endian = self.arch.endian();
        let out = &mut self.sections[self.cur.0 as usize].data_run(span).bytes;
        loop {
            let tok = cur.peek();
            let TokKind::Str(id) = tok.kind else {
                self.diags.error(tok.span, "expected a string literal");
                return true;
            };
            cur.advance();
            // Each source byte is one unit, including UTF-8 continuation
            // bytes. Adjacent literals share the terminating zero unit.
            let bytes = self.pool.get(id);
            if width == 1 {
                out.extend_from_slice(bytes);
            } else {
                let pos = out.len();
                out.resize(pos + bytes.len() * width, 0);
                let offset = if endian == crate::arch::Endian::Little {
                    0
                } else {
                    width - 1
                };
                for (unit, byte) in out[pos..].chunks_exact_mut(width).zip(bytes) {
                    unit[offset] = *byte;
                }
            }
            if matches!(cur.peek().kind, TokKind::Str(_)) {
                continue;
            }
            if terminate {
                out.resize(out.len() + width, 0);
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    fn dir_base64(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        if cur.at_end() {
            self.diags.error(span, "expected a string after `.base64`");
            return true;
        }
        let mut bytes = Vec::new();
        loop {
            let tok = cur.advance();
            // The lexer interprets escapes for .ascii. GAS requires the
            // literal spelling of each .base64 string, with no escapes.
            let raw = self.sm.span_text(tok.span).as_bytes();
            let result = match (tok.kind, raw) {
                (TokKind::Str(_), [b'"', encoded @ .., b'"']) => decode_base64(encoded, &mut bytes),
                _ => Err("expected a double-quoted string for `.base64`".into()),
            };
            if let Err(message) = result {
                self.diags.error(tok.span, message);
                cur.set_pos(cur.all().len());
                return true;
            }
            if cur.at_end() {
                break;
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                self.diags.error(
                    cur.peek().span,
                    "expected a comma between `.base64` strings",
                );
                cur.set_pos(cur.all().len());
                return true;
            }
        }
        // On a word-addressed target, pad only the final partial word,
        // even when the directive contains several strings.
        if matches!(self.arch.name(), "unsp" | "unsp11") && !bytes.len().is_multiple_of(2) {
            bytes.push(0);
        }
        self.map_data();
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        self.emit_bytes(&bytes, span);
        true
    }

    fn dir_leb(&mut self, cur: &mut Cursor<'_>, signed: bool, span: Span) -> bool {
        if self.in_absolute {
            self.absolute_labels.clear();
        } else {
            self.map_data();
        }
        let gas = self.options.dialect == Dialect::Gas;
        loop {
            if gas && (cur.at_end() || cur.check_punct(Punct::Comma)) {
                self.diags
                    .warning(span, "zero assumed for missing expression");
                self.leb_constant(0, false, signed, span);
            } else if !gas || !self.leb_literal(cur, signed, span) {
                let Some(e) = self.parse_expr(cur) else {
                    return true;
                };
                self.bind_here_to_item(e);
                if self.in_absolute {
                    let n = self
                        .eval_absolute(e, "value in absolute section")
                        .unwrap_or(0);
                    self.leb_constant(n as u128, n < 0, signed, span);
                } else if let Some(n) = self.eval_ref(e).ok().and_then(|v| v.as_abs()) {
                    let value = if !signed {
                        i128::from(n as u64)
                    } else if gas {
                        self.signed_leb_value(e, n)
                    } else {
                        i128::from(n)
                    };
                    self.leb_constant(value as u128, value < 0, signed, span);
                } else if !self.check_nobits(span) {
                    // A label difference may change during relaxation or
                    // require a RISC-V or MSP430 relocation pair.
                    self.push_frag(
                        FragKind::Leb128 {
                            value: e,
                            signed,
                            encoded: vec![0],
                        },
                        self.exprs.span(e),
                    );
                }
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    fn dir_space(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        if self.in_absolute {
            self.absolute_space(cur, 1, span);
            return true;
        }
        let Some(size) = self.parse_expr(cur) else {
            return true;
        };
        let fill = if cur.eat_punct(Punct::Comma).is_some() {
            match self.parse_expr(cur) {
                Some(e) => e,
                None => return true,
            }
        } else {
            self.exprs.int(0, span)
        };
        // A `.space` of a known size is a fill fragment to GNU as, which
        // marks its own start; one it cannot size yet is not.
        self.map_data();
        if self
            .eval_ref(size)
            .ok()
            .and_then(|v| v.as_abs())
            .is_some_and(|n| n > 0)
        {
            self.map_data_frag();
        }
        self.push_frag(
            FragKind::Space {
                size,
                fill,
                resolved: 0,
            },
            span,
        );
        true
    }

    fn dir_fill(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some(count_e) = self.parse_expr(cur) else {
            return true;
        };
        let Some(count) = self.eval_absolute(count_e, "`.fill` count") else {
            return true;
        };
        let mut size: i64 = 1;
        let mut value: i64 = 0;
        if cur.eat_punct(Punct::Comma).is_some() {
            let Some(e) = self.parse_expr(cur) else {
                return true;
            };
            size = self.eval_absolute(e, "`.fill` size").unwrap_or(1);
            if cur.eat_punct(Punct::Comma).is_some() {
                let Some(e) = self.parse_expr(cur) else {
                    return true;
                };
                value = self.eval_absolute(e, "`.fill` value").unwrap_or(0);
            }
        }
        if self.in_absolute {
            self.absolute_fill(count, size, value, span);
            return true;
        }
        if count < 0 || size < 0 {
            self.diags
                .error(span, "`.fill` count and size must not be negative");
            return true;
        }
        if !(0..=8).contains(&size) {
            self.diags
                .error(span, "`.fill` size must be between 0 and 8");
            return true;
        }
        let total = (count as u64).saturating_mul(size as u64);
        if total > (1 << 28) {
            self.diags
                .error(span, "`.fill` would emit more than 256 MiB");
            return true;
        }
        self.map_data();
        if total > 0 {
            self.map_data_frag();
        }
        // llvm-mc writes `.fill` as values, which consume a `.loc`.
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        // GNU as puts at most four bytes of the value first (in target
        // byte order), followed by zero bytes even on big-endian targets.
        let width = if self.options.dialect == Dialect::Gas {
            size.min(4)
        } else {
            size
        };
        let mut unit = self.arch.endian().bytes(value as u64, width as usize);
        unit.resize(size as usize, 0);
        self.emit_pattern(unit, total as usize, span);
        true
    }

    fn dir_incbin(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some(name) = self.expect_string(cur, "file name") else {
            return true;
        };
        use std::io::{Read, Seek, SeekFrom};

        let name = String::from_utf8_lossy(&name);
        let mut range = [0, u64::MAX];
        for (i, field) in range.iter_mut().enumerate() {
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
            if i == 0 && cur.check_punct(Punct::Comma) {
                continue;
            }
            let Some(e) = self.parse_expr(cur) else {
                return true;
            };
            let Some(n) = self.eval_absolute(e, "`.incbin` range") else {
                return true;
            };
            let Ok(n) = u64::try_from(n) else {
                self.diags
                    .error(span, "`.incbin` skip and count must be nonnegative");
                return true;
            };
            *field = n;
        }
        let [skip, count] = range;
        let Some(path) = self.find_include(&name) else {
            self.diags.error(span, format!("cannot find `{name}`"));
            return true;
        };
        // `.incbin` writes file contents directly to a fragment. GNU as
        // checks the input but advances no counter in the absolute section.
        if self.in_absolute {
            if !path.is_file() {
                self.diags.error(span, format!("cannot read `{name}`"));
            }
            return true;
        }
        if self.check_nobits(span) {
            return true;
        }
        self.map_data();
        if self.dwarf.line.pending {
            self.dwarf_data();
        }
        // Read directly into the data fragment. Limit the reader, rather
        // than loading a potentially large file to copy one small slice.
        let out = &mut self.cur_section().data_run(span).bytes;
        let before = out.len();
        let result = std::fs::File::open(&path).and_then(|mut file| {
            if skip != 0 {
                file.seek(SeekFrom::Start(skip))?;
            }
            file.take(count).read_to_end(out)
        });
        if let Err(e) = result {
            out.truncate(before);
            self.diags
                .error(span, format!("cannot read `{}`: {e}", path.display()));
        }
        true
    }

    // ---- layout -----------------------------------------------------------

    pub(crate) fn dir_align(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        power_of_two: bool,
    ) -> bool {
        self.align_with_fill(cur, span, power_of_two, 1)
    }

    fn align_with_fill(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        power_of_two: bool,
        width: usize,
    ) -> bool {
        if cur.at_end() {
            return true;
        }
        let Some(e) = self.parse_expr(cur) else {
            return true;
        };
        let Some(n) = self.eval_absolute(e, "alignment") else {
            return true;
        };
        if n < 0 || n > 60 && power_of_two {
            self.diags.error(span, "alignment is out of range");
            return true;
        }
        let align: u64 = if power_of_two || (n == 0 && self.in_absolute) {
            1u64 << n
        } else {
            if n == 0 {
                return true;
            }
            if !(n as u64).is_power_of_two() {
                self.diags
                    .error(span, format!("alignment {n} is not a power of two"));
                return true;
            }
            n as u64
        };

        let mut fill_expr = None;
        let mut max_skip = None;
        if cur.eat_punct(Punct::Comma).is_some() {
            if !cur.check_punct(Punct::Comma) {
                fill_expr = self.parse_expr(cur);
            }
            if cur.eat_punct(Punct::Comma).is_some()
                && let Some(e) = self.parse_expr(cur)
            {
                max_skip = self
                    .eval_absolute(e, "`.align` maximum skip")
                    .map(|v| v.max(0) as u64);
            }
        }

        // Executable sections pad with real no-ops so the padding stays
        // executable; everything else pads with zeroes.
        let fill = match fill_expr {
            Some(e) => {
                let value = self.eval_absolute(e, "fill value").unwrap_or(0);
                self.arch.endian().bytes(value as u64, width)
            }
            None if self.section(self.cur).flags.exec => Vec::new(),
            None => vec![0],
        };
        if self.in_absolute {
            if fill.iter().any(|&b| b != 0) {
                self.diags
                    .warning(span, "ignoring fill value in absolute section");
            }
            self.absolute_labels.clear();
            self.absolute_align(align, max_skip);
            return true;
        }
        // GNU as makes no fragment for an alignment of one byte, and marks
        // the start of any other: as code where no-ops pad it.
        // No-ops are for the instruction set of the last instruction, if one
        // has been assembled since the last fragment ended; see
        // `Section::nop_state`.
        let nop_state = self
            .section(self.cur)
            .nop_state
            .clone()
            .unwrap_or_else(|| self.arch_state.clone());
        if align > 1 {
            if fill.is_empty() {
                self.map_code_align(&nop_state);
            } else {
                self.map_data_frag();
            }
        }
        // A target whose linker deletes instructions cannot have the
        // alignment settled here; see `Architecture::align_reloc`. The state
        // that decides it is the one in force at the directive, as it is in
        // GNU as, which reads `.option norvc` and `.option norelax` the same
        // way for it. A flat image has no linker to hand it to, and an object
        // for another machine no relocation to carry it, so both settle the
        // alignment here as every other target does. The maximum skip goes
        // with it: GNU as passes it to the ordinary alignment and not to
        // this one, since only the linker knows how far it will have to
        // skip.
        if fill.is_empty()
            && self.options.relocatable
            && self.arch.elf_machine() == self.target().elf_machine()
            && let Some((unit, kind)) = self.arch.align_reloc(&self.arch_state, align)
        {
            self.push_frag(
                FragKind::Align {
                    align: unit,
                    nop_state: Some(nop_state.clone()),
                    fill,
                    max_skip: None,
                    pad: 0,
                },
                span,
            );
            let pad = align - unit;
            let value = self.exprs.int(pad, span);
            let nops = self.arch.nop_fill(&nop_state, pad);
            let s = self.cur_section();
            s.emit_variants(
                vec![crate::section::Variant {
                    bytes: nops,
                    fixups: vec![crate::section::Fixup {
                        offset: 0,
                        expr: value,
                        kind,
                        span,
                    }],
                }],
                span,
            );
            self.section_mut(self.cur).align = self.section(self.cur).align.max(align);
            return true;
        }
        self.push_frag(
            FragKind::Align {
                align,
                nop_state: fill.is_empty().then_some(nop_state),
                fill,
                max_skip,
                pad: 0,
            },
            span,
        );
        self.section_mut(self.cur).align = self.section(self.cur).align.max(align);
        true
    }

    // ---- sections ---------------------------------------------------------

    fn subsection_number(&mut self, cur: &mut Cursor<'_>) -> u16 {
        let at = cur.peek().span;
        let Some(n) = self
            .parse_expr(cur)
            .and_then(|e| self.eval_absolute(e, "subsection number"))
        else {
            return 0;
        };
        if !(0..=8192).contains(&n) {
            self.diags
                .error(at, "subsection number must be between 0 and 8192");
            return 0;
        }
        n as u16
    }

    fn dir_section(&mut self, cur: &mut Cursor<'_>, span: Span, push: bool) -> bool {
        let tok = cur.peek();
        let gas_elf = self.options.dialect == Dialect::Gas
            && self.options.format == crate::output::Format::Elf;
        let name = match tok.kind {
            TokKind::Str(i) => {
                cur.advance();
                let s = String::from_utf8_lossy(self.pool.get(i));
                self.interner.intern(&s)
            }
            // A name is everything up to a comma or a space, as GNU as reads
            // it: `.note.GNU-stack` is one name, not a subtraction.
            _ if matches!(tok.kind, TokKind::Ident(_))
                || (gas_elf && !tok.is_eol() && !tok.is_punct(Punct::Comma)) =>
            {
                let first = cur.advance();
                let mut last = first;
                while !cur.peek().is_eol()
                    && !cur.peek().is_punct(Punct::Comma)
                    && !cur.peek().preceded_by_space
                {
                    last = cur.advance();
                }
                if last.span == first.span
                    && let TokKind::Ident(n) = first.kind
                    && !self.options.sectname_subst
                {
                    n
                } else {
                    let at = first.span.to(last.span);
                    let text = self.sm.span_text(at);
                    if self.options.sectname_subst && text.contains("%S") {
                        // Substitute once. A quoted section can itself contain
                        // "%S", and successive "%S%S" directives can double
                        // the size on every line of a tiny input.
                        let current = self.interner.get(self.section(self.cur).name);
                        let extra = current
                            .len()
                            .saturating_sub(2)
                            .saturating_mul(text.matches("%S").count());
                        if text.len().saturating_add(extra) > 1 << 20 {
                            self.diags.error(at, "expanded section name exceeds 1 MiB");
                            return true;
                        }
                        self.interner.intern(&text.replace("%S", current))
                    } else {
                        self.interner.intern(text)
                    }
                }
            }
            _ => {
                self.diags.error(tok.span, "expected a section name");
                return true;
            }
        };

        let text = self.interner.get(name).to_string();
        // GNU as for MSP430 refers to the C runtime's set-up routine for the
        // section as soon as it is named; see `Architecture::section_symbols`.
        for sym in self.target().section_symbols(&text) {
            self.refer_to_symbol(sym, tok.span);
        }

        // ELF .pushsection permits an optional number before the flags.
        // COFF .section also accepts a number in place of quoted flags.
        let subsection = if (push || self.options.format.is_coff())
            && cur.peek().is_punct(Punct::Comma)
            && !matches!(cur.nth(1).kind, TokKind::Str(_))
            && self.options.dialect == Dialect::Gas
        {
            cur.advance();
            self.subsection_number(cur)
        } else {
            0
        };

        // A COFF section's attributes are its own: flag letters that mean
        // different things, and a COMDAT selection where ELF has a type.
        if self.options.format.is_coff() {
            let (mut kind, mut flags) = builtin_section_kind(&text)
                .unwrap_or((SectionKind::Progbits, SectionFlags::default()));
            flags.tls = false;
            let mut info = None;
            let mut key = name;
            if cur.eat_punct(Punct::Comma).is_some() {
                let (attributes, unique, k) =
                    crate::coff::parse_section_attributes(self, &mut *cur, &text, span);
                flags = crate::coff::section_flags(attributes.characteristics);
                kind = k;
                info = Some(attributes);
                // Different keys can share the same COFF section name.
                if let Some(id) = unique {
                    key = self.interner.intern(&format!("{text}\0unique\0{id}"));
                } else if let Some(sym) = attributes.comdat.and_then(|c| c.symbol) {
                    let sym = self.interner.get(self.symbols.get(sym).name).to_string();
                    key = self.interner.intern(&format!("{text}\0{sym}"));
                }
            }
            let id = self.get_or_create_section(key, kind, flags, 1);
            // The first description of a section is the one that counts.
            if let Some(info) = info {
                self.coff.sections.entry(id).or_insert(info);
            }
            if push {
                self.push_section_stack();
            }
            self.set_subsection(id, subsection);
            return true;
        }

        if let Some(id) = self.elf_section(cur, name, &text, span) {
            if push {
                self.push_section_stack();
            }
            self.set_subsection(id, subsection);
            if self.dwarf.line.source.on {
                self.dwarf_section_named(id);
            }
        }
        true
    }

    /// The type after `@` or `%` can be a number. Clang uses this form
    /// for processor-specific types such as MIPS's `@0x7000001e`.
    fn elf_section_kind(&mut self, cur: &mut Cursor<'_>) -> Option<SectionKind> {
        if let TokKind::Int(n) = cur.peek().kind {
            let tok = cur.advance();
            return match u32::try_from(n) {
                Ok(n) if n != 0 => Some(crate::output::elf::numeric_kind(n)),
                _ => {
                    self.diags
                        .error(tok.span, "invalid ELF section type number");
                    None
                }
            };
        }
        let (name, span) = self.expect_name(cur)?;
        let name = self.interner.get(name).to_ascii_lowercase();
        Some(match name.as_str() {
            "progbits" => SectionKind::Progbits,
            "nobits" => SectionKind::Nobits,
            "note" => SectionKind::Note,
            "init_array" => SectionKind::InitArray,
            "fini_array" => SectionKind::FiniArray,
            "preinit_array" => SectionKind::PreinitArray,
            "unwind" if self.target().elf_machine() == 62 => SectionKind::Elf(0x7000_0001),
            _ => {
                self.diags
                    .error(span, format!("unsupported ELF section type `{name}`"));
                return None;
            }
        })
    }

    // ---- symbols ----------------------------------------------------------

    fn dir_binding(&mut self, cur: &mut Cursor<'_>, binding: Binding, _span: Span) -> bool {
        loop {
            let Some((name, span)) = self.expect_name(cur) else {
                return true;
            };
            let id = self.symbols.intern(name, span);
            let elf = self.options.format == crate::output::Format::Elf;
            let sym = self.symbols.get_mut(id);
            if matches!(sym.value, SymbolValue::Register(_)) && binding != Binding::Local {
                self.diags.error(span, "a register alias must remain local");
                return true;
            }
            // GNU as keeps a symbol weak once `.weak` has named it, whatever
            // `.globl` says after, where llvm-mc refuses the pair.
            let keep = elf && sym.binding == Binding::Weak;
            if !keep {
                sym.binding = binding;
            }
            sym.declared = true;
            if binding == Binding::Local {
                sym.declared_local = true;
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    fn dir_visibility(&mut self, cur: &mut Cursor<'_>, vis: Visibility, _span: Span) -> bool {
        loop {
            let Some((name, span)) = self.expect_name(cur) else {
                return true;
            };
            let id = self.symbols.intern(name, span);
            let sym = self.symbols.get_mut(id);
            sym.visibility = vis;
            sym.declared = true;
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    /// True for `.set word` — a single identifier and nothing else, which no
    /// assignment can be. Returning `false` from the table sends it on to the
    /// architecture's directive hook.
    /// Whether a `.file` is the numbered form, which is DWARF's whatever the
    /// object format; `.file "name"` alone is the source file's name.
    fn is_numbered_file(cur: &Cursor<'_>) -> bool {
        matches!(
            cur.peek().kind,
            TokKind::Int(_) | TokKind::Punct(Punct::Minus)
        )
    }

    fn is_set_option(cur: &Cursor<'_>) -> bool {
        let rest = cur.rest();
        rest.len() == 1 && matches!(rest[0].kind, TokKind::Ident(_))
    }

    /// .eqv and == preserve an unbound expression for later uses. The
    /// symbol itself is still a protected definition, just like .equiv.
    pub(crate) fn define_eqv(&mut self, name: Name, span: Span, cur: &mut Cursor<'_>) {
        let mark = self.exprs.len();
        self.exprs.defining_eqv = true;
        let parsed = self.parse_expr(cur);
        self.exprs.defining_eqv = false;
        let Some(expr) = parsed else {
            return;
        };
        let id = self.symbols.intern(name, span);
        if !self.prepare_assignment(id, span, true) {
            return;
        }
        self.exprs.remember_eqv(name, mark, expr);
        self.copy_alias_attributes(id, expr, 0);
        let symbol = self.symbols.get_mut(id);
        symbol.value = SymbolValue::Expr(expr);
        symbol.def_span = span;
        symbol.redefinable = false;
        self.symbols.mark_defined(id);
    }

    /// `.set name, value`, and the spellings that mean the same.
    ///
    /// `flags` are the target flags the directive puts on the alias on top of
    /// the ones its value carries; see [`Architecture::alias_directive`].
    ///
    /// [`Architecture::alias_directive`]: crate::arch::Architecture::alias_directive
    pub(crate) fn dir_set(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        once_only: bool,
        flags: u8,
    ) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` after the symbol name");
            return true;
        }
        #[cfg(feature = "x86")]
        if self.x86_register_assignment(name, nspan, cur.rest(), once_only) {
            cur.set_pos(cur.all().len());
            return true;
        }
        let mark = self.exprs.len();
        let Some(e) = self.parse_expr(cur) else {
            return true;
        };
        let id = self.symbols.intern(name, nspan);
        if !self.prepare_assignment(id, nspan, once_only) {
            return true;
        }
        if self.options.dialect == Dialect::Gas {
            // In `.set n,n+1` the right-hand n still has the old value.
            self.bind_set_values(mark);
        }
        self.copy_alias_attributes(id, e, flags);
        let sym = self.symbols.get_mut(id);
        sym.value = SymbolValue::Expr(e);
        sym.def_span = nspan;
        sym.redefinable = !once_only;
        self.symbols.mark_defined(id);
        true
    }

    /// Both `.set alias, source` and `alias = source` use GNU as's
    /// `pseudo_set` semantics for ELF aliases.
    pub(crate) fn copy_alias_attributes(
        &mut self,
        id: crate::symbol::SymbolId,
        e: ExprRef,
        flags: u8,
    ) {
        // GNU as copies the symbol's size onto an alias of it, so a `.size`
        // given before the `.set` is the alias's size too and `@SIZE` of the
        // alias reads it. What is copied is a snapshot, taken whatever offset
        // the alias adds: a `.size` on the source after this point does not
        // reach the alias. A source still undefined here has no size to
        // snapshot, and there GNU as leaves the alias pointing at it, so the
        // alias ends up with whatever the source is given later -- but only
        // where the alias adds nothing, since an offset is what makes GNU as
        // settle the equate into a number instead.
        let head = match self
            .head_symbol(e)
            .map(|h| (self.exprs.get(h).kind.clone(), h))
        {
            Some((crate::expr::ExprKind::Sym(n), h)) => {
                let hspan = self.exprs.span(h);
                Some(self.symbols.intern(n, hspan))
            }
            Some((crate::expr::ExprKind::SymId(s), _)) => Some(s),
            _ => None,
        };
        // A symbol plus a number also carries the source's target flags onto
        // the alias: that is GNU as's `copy_symbol_attributes`, which
        // `pseudo_set` calls for a value that is `O_symbol` and which on ARM
        // assigns the Thumb marks, so an alias of a Thumb function is one
        // too. A difference of labels or a number is not `O_symbol` and
        // carries nothing. The source is the symbol as written, not what it
        // may itself be an alias of, since that is the symbol GNU as's
        // expression holds.
        let mut inherited = 0;
        if let Some(src) = head.filter(|s| *s != id) {
            let from = self.symbols.get(src);
            let (size, defined) = (from.size, from.is_defined());
            let (ty, size_from) = (from.ty, from.size_from);
            inherited = from.target_flags;
            let plain = self
                .eval_ref(e)
                .is_ok_and(|v| v.plus == Some(src) && v.minus.is_none() && v.addend == 0);
            let sym = self.symbols.get_mut(id);
            sym.size = if defined { size } else { None };
            sym.size_from = if defined {
                size_from
            } else {
                plain.then_some(src)
            };
            if self.options.format == crate::output::Format::Elf {
                sym.ty = sym.ty.inherit_elf_type(ty);
            }
        }
        self.symbols.get_mut(id).target_flags = inherited | flags;
    }

    fn dir_size(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` after the symbol name");
            return true;
        }
        let Some(e) = self.parse_expr(cur) else {
            return true;
        };
        let id = self.symbols.intern(name, nspan);
        let sym = self.symbols.get_mut(id);
        sym.size = Some(e);
        sym.declared = true;
        true
    }

    fn dir_type(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        let elf = self.options.format == crate::output::Format::Elf;
        // ELF also accepts the portable `.type name STT_FUNC` spelling.
        if cur.eat_punct(Punct::Comma).is_none() && !elf {
            self.diags.error(span, "expected `,` after the symbol name");
            return true;
        }
        if cur.eat_punct(Punct::At).is_none() && cur.eat_punct(Punct::Percent).is_none() {
            cur.eat_punct(Punct::Hash);
        }
        let tspan = cur.peek().span;
        let t = match cur.peek().kind {
            TokKind::Str(i) if elf => {
                cur.advance();
                String::from_utf8_lossy(self.pool.get(i)).to_ascii_lowercase()
            }
            TokKind::Int(n) if elf => {
                cur.advance();
                n.to_string()
            }
            _ => {
                let Some((name, _)) = self.expect_name(cur) else {
                    return true;
                };
                self.interner.get(name).to_ascii_lowercase()
            }
        };
        let t = t.trim_start_matches('@').trim_start_matches("stt_");
        let ty = match t {
            "function" | "func" | "2" => SymType::Func,
            "object" | "1" | "common" | "5" | "gnu_unique_object" => SymType::Object,
            "notype" | "0" => SymType::NoType,
            "tls_object" | "tls" | "6" => SymType::Tls,
            "gnu_indirect_function" | "gnu_ifunc" | "10" => SymType::GnuIfunc,
            other => {
                self.diags
                    .error(tspan, format!("unknown symbol type `{other}`"));
                return true;
            }
        };
        let unique = t == "gnu_unique_object";
        if unique || ty == SymType::GnuIfunc {
            if !elf || !matches!(self.target().elf_osabi(), 0 | 3) {
                self.diags
                    .error(tspan, format!("symbol type `{t}` requires GNU ELF"));
                return true;
            }
            if ty == SymType::GnuIfunc && self.target().elf_machine() == 8 {
                self.diags
                    .error(tspan, "GNU indirect functions are unsupported on MIPS");
                return true;
            }
            self.elf_symbols.gnu_osabi = true;
        }
        let id = self.symbols.intern(name, nspan);
        if elf
            && matches!(t, "common" | "5")
            && !matches!(self.symbols.get(id).value, SymbolValue::Common { .. })
        {
            // STT_COMMON starts as a tentative zero-size definition.
            // A later .comm supplies its size and alignment, or an
            // ordinary label may replace it at the point of definition.
            if !self.prepare_assignment(id, nspan, false) {
                return true;
            }
            let sym = self.symbols.get_mut(id);
            sym.value = SymbolValue::Common { size: 0, align: 1 };
            sym.def_span = nspan;
            sym.redefinable = false;
            sym.size_from = None;
            sym.target_flags = 0;
            if sym.binding != Binding::Weak {
                sym.binding = Binding::Global;
            }
        }
        let sym = self.symbols.get_mut(id);
        if elf {
            if matches!(sym.value, SymbolValue::Common { .. }) && (ty != SymType::Object || unique)
            {
                self.diags
                    .error(tspan, "cannot change the type of a common symbol");
                return true;
            }
            if unique {
                self.elf_symbols.unique.insert(id);
            } else if ty != SymType::Object {
                self.elf_symbols.unique.remove(&id);
            }
            // Naming the base type again keeps the more specific type.
            if unique
                || !matches!(
                    (sym.ty, ty),
                    (SymType::GnuIfunc, SymType::Func) | (SymType::Tls, SymType::Object)
                )
            {
                if sym.ty != SymType::NoType
                    && sym.ty != ty
                    && ty != SymType::NoType
                    && !matches!(
                        (sym.ty, ty),
                        (SymType::Func, SymType::GnuIfunc) | (SymType::Object, SymType::Tls)
                    )
                {
                    self.diags.warning(
                        tspan,
                        format!(
                            "symbol `{}` already has its type set",
                            self.interner.get(name)
                        ),
                    );
                }
                sym.ty = ty;
            }
        } else {
            sym.ty = ty;
        }
        sym.declared = true;
        true
    }

    /// Common blocks share size and alignment rules. The directive selects
    /// the binding, type and, for the x86-64 large model, the storage class.
    fn dir_comm(&mut self, cur: &mut Cursor<'_>, span: Span, directive: &str) -> bool {
        let lcomm = directive == ".lcomm";
        let large = directive == ".largecomm";
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` and a size");
            return true;
        }
        let Some(e) = self.parse_expr(cur) else {
            return true;
        };
        let Some(size) = self.eval_absolute(e, "`.comm` size") else {
            return true;
        };
        let elf = self.options.format == crate::output::Format::Elf;
        let mut explicit_segment = false;
        let mut given = None;
        let mut align_span = span;
        if cur.eat_punct(Punct::Comma).is_some() {
            align_span = cur.peek().span;
            if elf
                && !lcomm
                && let TokKind::Str(i) = cur.peek().kind
            {
                // The Sun assembler spelling always requests a global
                // common block, including after a .local declaration.
                cur.advance();
                if !matches!(self.pool.get(i), b"bss" | b".bss" | b"data" | b".data") {
                    self.diags.error(align_span, "invalid common segment");
                    return true;
                }
                explicit_segment = true;
            } else if let Some(e) = self.parse_expr(cur) {
                let v = self.eval_absolute(e, "`.comm` alignment").unwrap_or(1);
                if elf && v < 0 {
                    self.diags
                        .warning(align_span, "negative alignment, assuming zero");
                }
                given = Some(v.max(0) as u64);
            }
        }
        if size < 0 {
            self.diags.error(span, "`.comm` size must not be negative");
            return true;
        }
        let mut size = size as u64;
        let coff = self.options.format.is_coff();
        let id = self.symbols.intern(name, nspan);
        let sym = self.symbols.get(id);
        // GNU as keeps the first nonzero size, but computes alignment from
        // the retained size and the most recent alignment argument.
        if let SymbolValue::Common { size: old, .. } = sym.value
            && old != 0
            && old != size
        {
            let name = self.display_name(id);
            self.diags.warning(
                nspan,
                format!("size of `{name}` is already {old}, ignoring size {size}"),
            );
            size = old;
        }
        let ty = if directive == ".tls_common" || (elf && sym.ty == SymType::Tls) {
            SymType::Tls
        } else {
            SymType::Object
        };
        // Neither format has a local common block. `.lcomm` reserves the
        // object in `.bss` instead, and on ELF so does a `.comm` of a symbol
        // `.local` named first, which is where llvm-mc and GNU as put both.
        if lcomm || (elf && sym.declared_local && !explicit_segment) {
            let rule = self.target().local_common();
            let (align, sym_ty) = if lcomm {
                if given.is_some() && !coff && !rule.takes_align {
                    self.diags
                        .error(align_span, "`.lcomm` takes no alignment on this target");
                    return true;
                }
                // COFF objects follow llvm-mc, which packs `.bss`; the mingw
                // GNU as aligns by size there too.
                let implicit = if coff { 1 } else { (rule.align)(size) };
                (given.unwrap_or(implicit), rule.ty)
            } else {
                // GNU as reads an alignment of 0 as none here too.
                (given.filter(|&a| a != 0).unwrap_or(1), SymType::Object)
            };
            if !align.is_power_of_two() {
                self.diags
                    .error(align_span, "the alignment must be a power of two");
                return true;
            }
            // COFF has no symbol types to give; a thread-local block keeps
            // its type in `.bss`, as GNU as leaves it there.
            let ty = if coff {
                None
            } else if ty == SymType::Tls {
                Some(ty)
            } else if elf && matches!(sym.ty, SymType::Func | SymType::GnuIfunc) {
                Some(sym.ty)
            } else {
                Some(sym_ty)
            };
            self.reserve_bss((name, nspan), size, align, ty, span, large);
            if !lcomm {
                let sym = self.symbols.get_mut(id);
                if sym.binding != Binding::Weak {
                    sym.binding = Binding::Local;
                }
            }
            for sym in self.target().common_symbols() {
                self.refer_to_symbol(sym, nspan);
            }
            return true;
        }
        if !matches!(sym.value, SymbolValue::Common { .. })
            && !self.prepare_assignment(id, nspan, false)
        {
            return true;
        }
        // A COFF common block records only its size, and `.comm`'s alignment
        // is a power of two there, as both references read it. llvm-mc makes
        // the block at least that large, which is how the linker, placing it
        // at a boundary of its size, honours the alignment.
        let align = if coff {
            match given {
                Some(log2) if log2 > 5 => {
                    self.diags.error(
                        span,
                        format!(
                            "a COFF common block can be aligned to at most 32 bytes, not 2^{log2}"
                        ),
                    );
                    return true;
                }
                Some(log2) => {
                    size = size.max(1 << log2);
                    1 << log2
                }
                None => 1,
            }
        } else {
            match given {
                Some(align) if align != 0 => align,
                // GNU as, for every ELF target, aligns a block that names no
                // alignment, or 0, to its size rounded up to a power of two,
                // but to no more than 16 bytes. llvm-mc aligns it to 1.
                _ => size.max(1).next_power_of_two().min(16),
            }
        };
        // A repeated declaration retains its original nonzero size but the
        // most recent declaration determines the common section index.
        if large {
            self.elf_symbols.large_common.insert(id);
        } else {
            self.elf_symbols.large_common.remove(&id);
        }
        let sym = self.symbols.get_mut(id);
        sym.value = SymbolValue::Common { size, align };
        sym.redefinable = false;
        sym.def_span = nspan;
        sym.ty = ty;
        if !elf || sym.binding != Binding::Weak {
            sym.binding = Binding::Global;
        }
        for sym in self.target().common_symbols() {
            self.refer_to_symbol(sym, nspan);
        }
        true
    }

    /// Reserves `size` zero bytes in `.bss` for `name`, aligned to `align`,
    /// and leaves the current section as it was: what `.lcomm` does, and on
    /// ELF a `.comm` of a symbol declared `.local`.
    fn reserve_bss(
        &mut self,
        (name, nspan): (Name, Span),
        size: u64,
        align: u64,
        ty: Option<SymType>,
        span: Span,
        large: bool,
    ) {
        let bss = if large {
            let name = self.interner.intern(".lbss");
            let id = self.get_or_create_section(name, SectionKind::Nobits, SectionFlags::bss(), 1);
            self.section_mut(id).elf_processor_flags |= crate::output::elf::SHF_X86_64_LARGE;
            id
        } else {
            self.standard_section(".bss")
        };
        let saved = self.current_location();
        // GNU as's bss_alloc uses subsection 1, even if the source
        // switches to plain .bss later. This also applies to the .lbss
        // storage of a local x86-64 .largecomm.
        let gas_elf = self.options.dialect == Dialect::Gas
            && self.options.format == crate::output::Format::Elf;
        self.change_subsection((bss, u16::from(gas_elf)));
        // GNU as pads to the alignment with a fragment of zeros, which on ARM
        // and AArch64 is data the first time; the object itself it reserves
        // without marking anything.
        if align > 1 {
            self.map_data_frag();
        }
        self.align_to(align, span);
        // When moving a common block to .bss, GNU as keeps the previous
        // common value (its size) as an offset from the aligned position.
        if self.options.format == crate::output::Format::Elf
            && let Some(id) = self.symbols.lookup(name)
            && let SymbolValue::Common { size: old, .. } = self.symbols.get(id).value
        {
            self.symbols.get_mut(id).value = SymbolValue::Undefined;
            if old != 0 {
                let padding = self.exprs.int(old, span);
                self.reserve_zeros(padding, span);
            }
        }
        let size = self.exprs.int(size, span);
        // Both references give the symbol the object's size and type, as if
        // `.size` and `.type` had.
        if let Some(id) = self.define_label(&crate::parser::LabelDef::Named(name, nspan))
            && let Some(ty) = ty
        {
            let sym = self.symbols.get_mut(id);
            sym.ty = ty;
            sym.size = Some(size);
        }
        self.reserve_zeros(size, span);
        self.change_location(saved);
    }

    fn reserve_zeros(&mut self, size: ExprRef, span: Span) {
        let fill = self.exprs.int(0, span);
        self.cur_section().push(Fragment::new(
            FragKind::Space {
                size,
                fill,
                resolved: 0,
            },
            span,
        ));
    }

    // ---- conditionals -----------------------------------------------------

    pub(crate) fn dir_if(&mut self, cur: &mut Cursor<'_>, kind: &str, span: Span) -> bool {
        // A conditional nested inside a false branch is pushed inactive
        // without evaluating its condition, which may not even be resolvable.
        if !self.cond_active() {
            self.push_cond(Cond {
                active: false,
                taken: true,
                seen_else: false,
                span,
            });
            cur.set_pos(cur.all().len());
            return true;
        }
        let value = self.eval_condition(cur, kind);
        self.push_cond(Cond {
            active: value,
            taken: value,
            seen_else: false,
            span,
        });
        true
    }

    fn eval_condition(&mut self, cur: &mut Cursor<'_>, kind: &str) -> bool {
        match kind {
            ".ifdef" | ".ifndef" | ".ifnotdef" => {
                let defined = match self.expect_name(cur) {
                    Some((name, _)) => self.symbols.lookup(name).is_some_and(|id| {
                        let sym = self.symbols.get_mut(id);
                        // The lookup itself is a direct mention of a
                        // previously introduced .weakref target.
                        if !sym.is_defined() && self.elf_symbols.is_weak_target(id) {
                            sym.declared = true;
                        }
                        sym.is_defined()
                    }),
                    None => false,
                };
                if kind == ".ifdef" { defined } else { !defined }
            }
            ".ifc" | ".ifnc" => {
                let span = cur.remaining_span();
                cur.set_pos(cur.all().len());
                let args = self.sm.span_text(span);
                let Some((left, right)) = split_ifc(args) else {
                    self.diags.error(
                        span,
                        format!("expected two comma-separated operands for `{kind}`"),
                    );
                    return false;
                };
                (left == right) == (kind == ".ifc")
            }
            ".ifeqs" | ".ifnes" => {
                let Some(left) = self.expect_c_string(cur) else {
                    return false;
                };
                if cur.eat_punct(Punct::Comma).is_none() {
                    self.diags
                        .error(cur.peek().span, "expected `,` between strings");
                    cur.set_pos(cur.all().len());
                    return false;
                }
                let Some(right) = self.expect_c_string(cur) else {
                    return false;
                };
                (self.pool.get(left) == self.pool.get(right)) == (kind == ".ifeqs")
            }
            ".ifb" | ".ifnb" => {
                let blank = cur.at_end() || cur.is_empty();
                cur.set_pos(cur.all().len());
                if kind == ".ifb" { blank } else { !blank }
            }
            _ => {
                let mark = self.exprs.len();
                let Some(e) = self.parse_expr(cur) else {
                    return false;
                };
                // CC-RX R20UT3248EJ0115 p. 495 and Microchip AVR
                // Assembler §6.5. Only the preprocessor form on AVR.
                if self.options.dialect == Dialect::CcRx || kind == "#if" {
                    self.undefined_as_zero(mark);
                }
                let Some(v) = self.eval_absolute(e, "`.if` condition") else {
                    return false;
                };
                match kind {
                    ".ifeq" => v == 0,
                    ".ifgt" => v > 0,
                    ".ifge" => v >= 0,
                    ".iflt" => v < 0,
                    ".ifle" => v <= 0,
                    _ => v != 0,
                }
            }
        }
    }

    fn dir_elseif(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        self.dir_elseif_kind(cur, span, ".if")
    }

    /// `.elseif`, with the test of the `.if` variant `kind`: CC-RL's
    /// `$ELSEIFN` is an `.elseif` that tests like `.ifeq`.
    pub(crate) fn dir_elseif_kind(&mut self, cur: &mut Cursor<'_>, span: Span, kind: &str) -> bool {
        let Some(state) = self.cond_top() else {
            self.diags.error(span, "`.elseif` without a matching `.if`");
            cur.set_pos(cur.all().len());
            return true;
        };
        if state.seen_else {
            self.diags.error(span, "`.elseif` after `.else`");
            cur.set_pos(cur.all().len());
            return true;
        }
        if state.taken {
            // An earlier branch already won; skip this condition entirely
            // rather than evaluating something that may not resolve.
            self.set_cond_active(false);
            cur.set_pos(cur.all().len());
            return true;
        }
        // Evaluating the condition needs the enclosing conditional to look
        // active, which it is: `taken` is false only when no branch ran.
        let outer_active = self.enclosing_cond_active();
        let value = outer_active && self.eval_condition(cur, kind);
        self.set_cond_active(value);
        if value {
            self.mark_cond_taken();
        }
        true
    }

    fn dir_else(&mut self, span: Span) {
        let Some(state) = self.cond_top() else {
            self.diags.error(span, "`.else` without a matching `.if`");
            return;
        };
        if state.seen_else {
            self.diags.error(span, "duplicate `.else`");
            return;
        }
        let taken = state.taken;
        let outer_active = self.enclosing_cond_active();
        self.mark_cond_else();
        self.set_cond_active(outer_active && !taken);
        if !taken {
            self.mark_cond_taken();
        }
    }

    // ---- files ------------------------------------------------------------

    pub(crate) fn find_include(&self, name: &str) -> Option<PathBuf> {
        let direct = PathBuf::from(name);
        if direct.is_absolute() && direct.exists() {
            return Some(direct);
        }
        for dir in &self.options.include_paths {
            let p = dir.join(name);
            if p.exists() {
                return Some(p);
            }
        }
        direct.exists().then_some(direct)
    }

    fn dir_purgem(&mut self, cur: &mut Cursor<'_>) -> bool {
        let gas = self.options.dialect == Dialect::Gas;
        if gas && cur.at_end() {
            return true;
        }
        loop {
            if gas && (cur.at_end() || cur.check_punct(Punct::Comma)) {
                self.diags
                    .warning(cur.peek().span, "missing macro name in `.purgem`");
            } else {
                let Some((name, span)) = self.expect_name(cur) else {
                    return true;
                };
                let lowered = self.interner.get(name).to_ascii_lowercase();
                let key = self.interner.intern(&lowered);
                if self.macros.remove(&key).is_some() {
                    self.dwarf_macro_undef(span, lowered);
                } else {
                    let message = format!("no macro named `{lowered}` to purge");
                    if gas {
                        self.diags.warning(span, message);
                    } else {
                        self.diags.error(span, message);
                    }
                }
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        true
    }

    fn dir_include(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some(name) = self.expect_string(cur, "file name") else {
            return true;
        };
        let name = String::from_utf8_lossy(&name).into_owned();
        let Some(path) = self.find_include(&name) else {
            self.diags
                .error(span, format!("cannot find include file `{name}`"));
            return true;
        };
        self.include(&path, span);
        true
    }

    /// `.gnu_attribute <tag>, <value>`: one of the object's vendor-neutral
    /// build attributes, which on PowerPC is where the floating-point and
    /// vector ABIs a linker refuses to mix are recorded. Every ELF target
    /// has the directive. MIPS also derives tag 4 from the selected ABI.
    ///
    /// They land beside the processor's where the target has a
    /// build-attributes section of its own, as they do in GNU as for ARM and
    /// RISC-V, and in a `.gnu.attributes` where it has none, as on MIPS and
    /// PowerPC. See `Assembler::attribute_sections`.
    ///
    /// The tag is a number, and the value a number or a string.
    fn dir_gnu_attribute(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let tok = cur.peek();
        let TokKind::Int(tag) = tok.kind else {
            self.diags
                .error(tok.span, "`.gnu_attribute` expects a tag number");
            cur.set_pos(cur.all().len());
            return true;
        };
        if tag > u64::from(u32::MAX) {
            self.diags
                .error(tok.span, "`.gnu_attribute` tag is too large");
            cur.set_pos(cur.all().len());
            return true;
        }
        cur.advance();
        if !cur.peek().is_punct(Punct::Comma) {
            self.diags
                .error(span, "`.gnu_attribute` expects a comma and a value");
            cur.set_pos(cur.all().len());
            return true;
        }
        cur.advance();
        let tok = cur.peek();
        let value = match tok.kind {
            TokKind::Int(n) => crate::arch::AttrValue::Int(n),
            TokKind::Str(i) => {
                crate::arch::AttrValue::Str(String::from_utf8_lossy(self.pool.get(i)).into_owned())
            }
            _ => {
                self.diags
                    .error(tok.span, "`.gnu_attribute` expects a number or a string");
                cur.set_pos(cur.all().len());
                return true;
            }
        };
        cur.advance();
        // MIPS repeats its floating-point ABI tag in .MIPS.abiflags.
        #[cfg(feature = "mips")]
        if self.arch.elf_machine() == 8 && tag == 4 {
            match value {
                crate::arch::AttrValue::Int(n) if n <= u64::from(u8::MAX) => {
                    crate::arch::mips::abi::set_fp_abi(&mut self.arch_state, n as u8);
                }
                _ => self.diags.error(
                    tok.span,
                    "MIPS floating-point ABI tag 4 requires a byte value",
                ),
            }
            return true;
        }
        self.attr_overrides
            .retain(|&(v, t, _)| (v, t) != ("gnu", tag as u32));
        self.attr_overrides.push(("gnu", tag as u32, value));
        true
    }

    fn dir_arch(&mut self, cur: &mut Cursor<'_>, span: Span, cpu: bool) -> bool {
        let tok = cur.peek();
        let name = match tok.kind {
            TokKind::Str(i) => {
                cur.advance();
                String::from_utf8_lossy(self.pool.get(i)).into_owned()
            }
            // A bare name is whatever is written without spaces, since names
            // like `68000`, `78k0` and `x86-64` are not single identifiers.
            // GNU as for m68k lists extensions after commas, `68000,68881`,
            // so the whole run is offered first and the name before the first
            // comma after that.
            _ if !tok.is_eol() && !tok.is_punct(Punct::Comma) => {
                let mut first = None;
                let mut last = cur.advance();
                while !cur.peek().is_eol() && !cur.peek().preceded_by_space {
                    if cur.peek().is_punct(Punct::Comma) && first.is_none() {
                        first = Some((cur.pos(), last));
                    }
                    last = cur.advance();
                }
                let whole = self.sm.span_text(tok.span.to(last.span)).to_string();
                match first {
                    Some((pos, before)) if crate::arch::lookup(&whole).is_none() => {
                        cur.set_pos(pos);
                        self.sm.span_text(tok.span.to(before.span)).to_string()
                    }
                    _ => whole,
                }
            }
            _ => {
                self.diags.error(tok.span, "expected an architecture name");
                return true;
            }
        };
        // On ARM the directive names a CPU of the backend's own, which only
        // changes what the build attributes say; see
        // `Architecture::selects_cpu`.
        let mut state = self.arch_state.clone();
        match self
            .arch
            .selects_cpu(&mut state, &name.to_ascii_lowercase(), cpu)
        {
            Ok(true) => {
                self.arch_state = state;
                return true;
            }
            Err(msg) => {
                self.diags.error(span, msg);
                return true;
            }
            Ok(false) => {}
        }
        match crate::arch::lookup(&name) {
            Some(a) => self.switch_arch(a),
            None => {
                let avail = crate::arch::available().join(", ");
                self.diags.emit(
                    crate::diag::Diagnostic::error(span, format!("unknown architecture `{name}`"))
                        .with_help(format!("this build supports: {avail}")),
                );
            }
        }
        true
    }
}

/// Each argument is an independent standard Base64 string. The GAS
/// manual requires complete quartets, padded only at the end.
fn decode_base64(encoded: &[u8], out: &mut Vec<u8>) -> Result<(), String> {
    if encoded.contains(&b'\\') {
        return Err("escapes are not allowed in a `.base64` string".into());
    }
    let (groups, tail) = encoded.as_chunks::<4>();
    if encoded.is_empty() || !tail.is_empty() {
        return Err("a `.base64` string must contain a nonzero multiple of four characters".into());
    }
    out.reserve(groups.len() * 3);
    for (index, group) in groups.iter().enumerate() {
        let mut bits = 0u32;
        let mut padding = 0;
        for (pos, &c) in group.iter().enumerate() {
            let digit = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' if pos >= 2 && index + 1 == groups.len() => {
                    padding += 1;
                    0
                }
                b'=' => return Err("invalid padding in `.base64` string".into()),
                _ => {
                    return Err(format!(
                        "invalid character {:?} in `.base64` string",
                        char::from(c)
                    ));
                }
            };
            if padding != 0 && c != b'=' {
                return Err("invalid padding in `.base64` string".into());
            }
            bits = (bits << 6) | u32::from(digit);
        }
        out.extend_from_slice(&bits.to_be_bytes()[1..4 - padding]);
    }
    Ok(())
}

/// Whether `name` is one of GNU as's built-in section names, or a subsection
/// of it: `.tdata` and `.tdata.foo` are the thread-local data section, while
/// `.tdatax` is a section the source invented and gets no flags of its own.
fn builtin_section(name: &str, base: &str) -> bool {
    name == base || name.strip_prefix(base).is_some_and(|r| r.starts_with('.'))
}

/// What a section holds and how it is mapped, by name alone, for the names
/// GNU as knows; `None` for a name the source invented, which starts with
/// nothing.
fn builtin_section_kind(name: &str) -> Option<(SectionKind, SectionFlags)> {
    // A thread-local section is written data that the linker copies into
    // each thread's block rather than mapping, so it carries `SHF_TLS` on
    // top of what `.data` and `.bss` carry.
    let tls = SectionFlags {
        tls: true,
        ..SectionFlags::data()
    };
    Some(match name {
        _ if builtin_section(name, ".text") || name == ".init" || name == ".fini" => {
            (SectionKind::Progbits, SectionFlags::text())
        }
        _ if builtin_section(name, ".rodata") || name == ".rodata1" => {
            (SectionKind::Progbits, SectionFlags::rodata())
        }
        _ if builtin_section(name, ".init_array") => (SectionKind::InitArray, SectionFlags::data()),
        _ if builtin_section(name, ".fini_array") => (SectionKind::FiniArray, SectionFlags::data()),
        _ if builtin_section(name, ".preinit_array") => {
            (SectionKind::PreinitArray, SectionFlags::data())
        }
        _ if builtin_section(name, ".note") && name != ".note.GNU-stack" => {
            (SectionKind::Note, SectionFlags::default())
        }
        _ if builtin_section(name, ".tdata") => (SectionKind::Progbits, tls),
        _ if builtin_section(name, ".tbss") => (SectionKind::Nobits, tls),
        _ if builtin_section(name, ".data") || name == ".data1" => {
            (SectionKind::Progbits, SectionFlags::data())
        }
        _ if builtin_section(name, ".bss") => (SectionKind::Nobits, SectionFlags::data()),
        _ => return None,
    })
}

/// The flags a built-in section gets when `.section` writes some of its own.
///
/// GNU as adds the name's own flags to what was written where the two agree,
/// so `.section .text.hot,"a"` is still executable and
/// `.section .rodata.str1.1,"aMS"` is still read-only; where they do not, it
/// warns and takes what was written, so `.section .init,"aw"` is a writable
/// section that nothing executes. `M` and `S` describe the contents rather
/// than the mapping and never count as a disagreement, nor do
/// group membership and additional ELF-specific flags.
fn builtin_section_flags(builtin: SectionFlags, written: SectionFlags) -> SectionFlags {
    let disagrees = (written.alloc && !builtin.alloc)
        || (written.write && !builtin.write)
        || (written.exec && !builtin.exec)
        || (written.tls && !builtin.tls);
    if disagrees {
        written
    } else {
        SectionFlags {
            merge: written.merge,
            strings: written.strings,
            group: written.group,
            ..builtin
        }
    }
}

/// The width a `.dc`, `.dcb` or `.ds` suffix names, a word where it has none.
fn motorola_width(directive: &str) -> u8 {
    match directive.rsplit_once('.') {
        Some((_, "b")) => 1,
        Some((_, "l")) => 4,
        _ => 2,
    }
}
