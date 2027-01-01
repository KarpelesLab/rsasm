//! The directives Darwin's assembler has and GNU as's ELF ports do not, and
//! the ones whose meaning changes in a Mach-O object.
//!
//! They are only looked up when the output is Mach-O: `.const` or `.zerofill`
//! mean nothing to an ELF object, and `.align 3` means eight bytes here but
//! three on x86 ELF.

use super::{
    BuildVersion, LC_BUILD_VERSION, LC_VERSION_MIN_IPHONEOS, LC_VERSION_MIN_MACOSX,
    LC_VERSION_MIN_TVOS, LC_VERSION_MIN_WATCHOS, N_ALT_ENTRY, N_NO_DEAD_STRIP, N_SYMBOL_RESOLVER,
    N_WEAK_DEF, N_WEAK_REF, REFERENCE_FLAG_UNDEFINED_LAZY, SectionInfo,
};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::lexer::{Punct, TokKind};
use crate::parser::LabelDef;
use crate::section::{FragKind, Fragment, SectionFlags, SectionId, SectionKind};
use crate::source::Span;
use crate::symbol::{Binding, SymType, SymbolValue, Visibility};

/// Mach-O's fixed width for a segment or section name.
const NAME_MAX: usize = 16;

enum SymbolAttr {
    Global,
    PrivateExtern,
    Flags(u16),
}

impl Assembler {
    /// The section `segment,section` names, created with `info` (or the
    /// type and attributes its name implies) if it is new.
    pub(crate) fn macho_section(
        &mut self,
        segment: &str,
        section: &str,
        info: Option<(u32, u32, u32)>,
    ) -> SectionId {
        let name = self.interner.intern(&format!("{segment},{section}"));
        if let Some(id) = self.sections.iter().find(|s| s.name == name).map(|s| s.id) {
            return id;
        }
        // A section llvm-mc knows from the start keeps what it knows of it.
        let known = super::precreated(&self.macho.deployment, segment, section);
        let (ty, attrs, reserved2) = match known {
            Some((ty, attrs)) => (ty, attrs, 0),
            None => info.unwrap_or((super::S_REGULAR, 0, 0)),
        };
        let zerofill = matches!(
            ty,
            super::S_ZEROFILL | super::S_GB_ZEROFILL | super::S_THREAD_LOCAL_ZEROFILL
        );
        // What the rest of the assembler needs to know of a section: whether
        // it takes bytes, and whether alignment in it pads with no-ops.
        let flags = SectionFlags {
            alloc: true,
            write: segment == "__DATA",
            exec: attrs & super::S_ATTR_PURE_INSTRUCTIONS != 0,
            ..SectionFlags::default()
        };
        let kind = if zerofill {
            SectionKind::Nobits
        } else {
            SectionKind::Progbits
        };
        let id = self.get_or_create_section(name, kind, flags, 1);
        self.macho
            .section_marks
            .insert(id, self.symbols.len() as u32);
        self.macho.sections.insert(
            id,
            SectionInfo {
                ty,
                attrs,
                reserved2,
            },
        );
        id
    }

    /// The value of `e`, where it is a difference of two labels that are a
    /// fixed distance apart where it is read, in a Mach-O object.
    ///
    /// llvm-mc folds such a difference as it reads the data directive, before
    /// it has cut the sections into atoms, and only later decides that a
    /// difference it could not fold then spans two atoms and needs a pair of
    /// relocations. So `.long _b - _a` is a number after both labels, with
    /// only fixed-size code between them, and a relocation pair before them.
    pub(crate) fn macho_fixed_difference(&mut self, e: crate::expr::ExprRef) -> Option<i64> {
        if self.options.format != crate::output::Format::MachO || !self.options.relocatable {
            return None;
        }
        // Leave forward references untouched. For a known difference use
        // the evaluator that preserves aliases: only direct label operands
        // can be folded here. Aliases wait for the atom check at layout.
        self.eval_ref(e).ok()?.minus?;
        let v = self.eval(e).ok()?;
        let (Some(plus), Some(minus)) = (v.plus, v.minus) else {
            return None;
        };
        let position = |id| match self.symbols.get(id).value {
            SymbolValue::Label { section, frag } => Some((section, frag)),
            _ => None,
        };
        let d = crate::arch::fixed_distance(
            &self.sections,
            &self.exprs,
            &self.symbols,
            position(minus)?,
            position(plus)?,
        )?;
        Some(d.wrapping_add(v.addend))
    }

    /// Runs a directive that means something different, or only something, in
    /// a Mach-O object. Returns whether it was one.
    pub(crate) fn macho_directive(&mut self, text: &str, cur: &mut Cursor<'_>, span: Span) -> bool {
        match text {
            // Darwin's named form marks a symbol without switching state.
            // The bare directive is handled by the instruction backend.
            #[cfg(feature = "arm")]
            ".thumb_func"
                if !cur.at_end()
                    && super::Cpu::for_arch(self.target()) == Some(super::Cpu::Arm) =>
            {
                if let Some((name, span)) = self.expect_name(cur) {
                    let id = self.symbols.intern(name, span);
                    let desc = self.macho.symbol_desc.entry(id).or_default();
                    desc.bits |= super::arm::N_ARM_THUMB_DEF;
                    desc.thumb_func = true;
                }
                true
            }
            ".section" => self.macho_dir_section(cur, span),
            ".zerofill" => self.macho_dir_zerofill(cur, span),
            ".tbss" => self.macho_dir_tbss(cur, span),
            ".lcomm" => self.macho_dir_lcomm(cur, span),
            ".comm" => self.macho_dir_comm(cur, span),
            // Darwin counts `.align` in bits on every machine.
            ".align" => self.dir_align(cur, span, true),
            ".rodata" => {
                self.diags.error(
                    span,
                    "Mach-O has no `.rodata`; read-only data goes in `.const` \
                     (`__TEXT,__const`)",
                );
                true
            }
            _ if super::shorthand(text).is_some() => {
                let id = self.standard_section(text);
                self.set_section(id);
                true
            }
            ".globl" | ".global" => self.macho_symbols(cur, SymbolAttr::Global),
            ".desc" => self.macho_dir_desc(cur, span),
            ".private_extern" => self.macho_symbols(cur, SymbolAttr::PrivateExtern),
            ".weak_definition" => self.macho_symbols(cur, SymbolAttr::Flags(N_WEAK_DEF)),
            ".weak_reference" => self.macho_symbols(cur, SymbolAttr::Flags(N_WEAK_REF)),
            ".weak_def_can_be_hidden" => {
                self.macho_symbols(cur, SymbolAttr::Flags(N_WEAK_DEF | N_WEAK_REF))
            }
            ".alt_entry" => self.macho_symbols(cur, SymbolAttr::Flags(N_ALT_ENTRY)),
            ".symbol_resolver" => self.macho_symbols(cur, SymbolAttr::Flags(N_SYMBOL_RESOLVER)),
            ".reference" | ".no_dead_strip" => {
                self.macho_symbols(cur, SymbolAttr::Flags(N_NO_DEAD_STRIP))
            }
            ".lazy_reference" => self.macho_symbols(
                cur,
                SymbolAttr::Flags(N_NO_DEAD_STRIP | REFERENCE_FLAG_UNDEFINED_LAZY),
            ),
            ".subsections_via_symbols" => {
                self.macho.subsections_via_symbols = true;
                true
            }
            ".build_version" => self.macho_dir_build_version(cur, span),
            ".macosx_version_min" => self.macho_dir_version_min(cur, span, LC_VERSION_MIN_MACOSX),
            ".ios_version_min" => self.macho_dir_version_min(cur, span, LC_VERSION_MIN_IPHONEOS),
            ".tvos_version_min" => self.macho_dir_version_min(cur, span, LC_VERSION_MIN_TVOS),
            ".watchos_version_min" => self.macho_dir_version_min(cur, span, LC_VERSION_MIN_WATCHOS),
            ".linker_option" => self.macho_dir_linker_option(cur, span),
            ".loh" if super::Cpu::for_arch(self.target()) == Some(super::Cpu::Arm64) => {
                self.macho_dir_loh(cur)
            }
            ".indirect_symbol" => self.macho_dir_indirect_symbol(cur, span),
            ".data_region" => self.macho_dir_data_region(cur, span),
            ".end_data_region" => {
                match self.macho.data_regions.last_mut() {
                    Some(region) if region.end.is_none() => {
                        let end = self.anon_label(span);
                        if let Some(region) = self.macho.data_regions.last_mut() {
                            region.end = Some(end);
                        }
                    }
                    _ => self
                        .diags
                        .error(span, "`.end_data_region` without a `.data_region`"),
                }
                true
            }
            ".set" | ".equ" | ".equiv" => {
                if let Some(n) = cur.peek().ident() {
                    let id = self.symbols.intern(n, span);
                    self.macho.symbol_desc.entry(id).or_default().bits |= N_NO_DEAD_STRIP;
                }
                self.dir_set(cur, span, text == ".equiv", 0)
            }
            _ => false,
        }
    }

    /// `.desc symbol, value` replaces the 16 bits of Mach-O's n_desc.
    fn macho_dir_desc(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags
                .error(span, "expected `,` and a symbol descriptor");
            return true;
        }
        let Some(e) = self.parse_expr(cur) else {
            return true;
        };
        let Some(value) = self.eval_absolute(e, "symbol descriptor") else {
            return true;
        };
        if !(i64::from(i16::MIN)..=i64::from(u16::MAX)).contains(&value) {
            self.diags.error(
                self.exprs.span(e),
                "a Mach-O symbol descriptor must fit in 16 bits",
            );
            return true;
        }
        let id = self.symbols.intern(name, nspan);
        let sym = self.symbols.get_mut(id);
        sym.declared = true;
        let desc = self.macho.symbol_desc.entry(id).or_default();
        desc.bits = value as u16;
        desc.explicit_after = sym.is_defined().then_some(sym.def_order);
        true
    }

    /// Darwin attributes declare the symbols even without a use or definition.
    fn macho_symbols(&mut self, cur: &mut Cursor<'_>, attr: SymbolAttr) -> bool {
        loop {
            let Some((name, span)) = self.expect_name(cur) else {
                return true;
            };
            if !matches!(attr, SymbolAttr::Flags(N_ALT_ENTRY))
                && super::is_temporary(self.interner.get(name))
            {
                self.diags.error(span, "non-local symbol required");
                return true;
            }
            let id = self.symbols.intern(name, span);
            let sym = self.symbols.get_mut(id);
            if matches!(sym.value, SymbolValue::Register(_)) {
                self.diags.error(span, "a register alias must remain local");
                return true;
            }
            sym.declared = true;
            match attr {
                SymbolAttr::Global => {
                    sym.binding = Binding::Global;
                    if let Some(desc) = self.macho.symbol_desc.get_mut(&id) {
                        desc.bits &= !REFERENCE_FLAG_UNDEFINED_LAZY;
                    }
                }
                SymbolAttr::PrivateExtern => {
                    sym.binding = Binding::Global;
                    sym.visibility = Visibility::Hidden;
                }
                SymbolAttr::Flags(bits) => {
                    let bits = if sym.is_defined() {
                        bits & !REFERENCE_FLAG_UNDEFINED_LAZY
                    } else {
                        bits
                    };
                    self.macho.symbol_desc.entry(id).or_default().bits |= bits;
                }
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                return true;
            }
        }
    }

    /// A segment or section name: an identifier, at most sixteen bytes.
    fn macho_name(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<String> {
        let tok = cur.peek();
        let Some(n) = tok.ident() else {
            self.diags
                .error(tok.span, format!("expected a {what} name"));
            return None;
        };
        cur.advance();
        let name = self.interner.get(n).to_string();
        if name.len() > NAME_MAX {
            self.diags.error(
                tok.span,
                format!(
                    "a Mach-O {what} name is at most {NAME_MAX} characters, and `{name}` is longer"
                ),
            );
            return None;
        }
        Some(name)
    }

    /// `.section SEGMENT,SECTION[,TYPE[,ATTRIBUTE+...[,STUB_SIZE]]]`.
    fn macho_dir_section(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((segment, section)) = self.macho_pair(cur) else {
            return true;
        };
        let mut info = None;
        if cur.eat_punct(Punct::Comma).is_some() && !cur.at_end() {
            let Some(tname) = self.macho_word(cur, "section type") else {
                return true;
            };
            let Some(ty) = super::section_type(&tname) else {
                self.diags
                    .error(span, format!("unknown Mach-O section type `{tname}`"));
                return true;
            };
            let mut attrs = 0;
            let mut stub_size = None;
            if cur.eat_punct(Punct::Comma).is_some() && !cur.at_end() {
                loop {
                    let Some(a) = self.macho_word(cur, "section attribute") else {
                        return true;
                    };
                    let Some(bit) = super::section_attribute(&a) else {
                        self.diags
                            .error(span, format!("unknown Mach-O section attribute `{a}`"));
                        return true;
                    };
                    attrs |= bit;
                    if cur.eat_punct(Punct::Plus).is_none() {
                        break;
                    }
                }
                if cur.eat_punct(Punct::Comma).is_some() && !cur.at_end() {
                    if ty != super::S_SYMBOL_STUBS {
                        self.diags.error(
                            cur.peek().span,
                            "only a `symbol_stubs` section accepts a stub size",
                        );
                        return true;
                    }
                    let Some(e) = self.parse_expr(cur) else {
                        return true;
                    };
                    let Some(n) = self.eval_absolute(e, "stub size") else {
                        return true;
                    };
                    let Ok(n) = u32::try_from(n) else {
                        self.diags.error(
                            self.exprs.span(e),
                            "a Mach-O stub size must be an unsigned 32-bit value",
                        );
                        return true;
                    };
                    stub_size = Some(n);
                }
            }
            // LLVM accepts an explicit zero in reserved2.
            if ty == super::S_SYMBOL_STUBS && stub_size.is_none() {
                self.diags
                    .error(span, "a `symbol_stubs` section needs a stub size");
                return true;
            }
            info = Some((ty, attrs, stub_size.unwrap_or(0)));
        }
        let id = self.macho_section(&segment, &section, info);
        self.set_section(id);
        true
    }

    /// `SEGMENT,SECTION`.
    fn macho_pair(&mut self, cur: &mut Cursor<'_>) -> Option<(String, String)> {
        let segment = self.macho_name(cur, "segment")?;
        if cur.eat_punct(Punct::Comma).is_none() {
            let tok = cur.peek();
            self.diags.error(
                tok.span,
                "a Mach-O section is named `SEGMENT,SECTION`, as in `__TEXT,__text`",
            );
            return None;
        }
        let section = self.macho_name(cur, "section")?;
        Some((segment, section))
    }

    fn macho_word(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<String> {
        let tok = cur.peek();
        match tok.kind {
            TokKind::Ident(n) => {
                cur.advance();
                Some(self.interner.get(n).to_string())
            }
            // A number-led word such as `4byte_literals` does not lex as an
            // identifier; its text is still the word.
            TokKind::BadNumber(n) => {
                cur.advance();
                Some(self.interner.get(n).to_string())
            }
            _ => {
                self.diags.error(tok.span, format!("expected a {what}"));
                None
            }
        }
    }

    /// Reserves `size` bytes for `name` in a zero-filled section, aligned to
    /// `1 << align`, without leaving the current section.
    fn macho_reserve(
        &mut self,
        section: SectionId,
        name: crate::intern::Name,
        nspan: Span,
        size: i64,
        align: u64,
    ) {
        let saved = self.cur;
        self.cur = section;
        self.align_to(align, nspan);
        self.define_label(&LabelDef::Named(name, nspan));
        let size = self.exprs.int(size as u64, nspan);
        let fill = self.exprs.int(0, nspan);
        self.cur_section().push(Fragment::new(
            FragKind::Space {
                size,
                fill,
                resolved: 0,
            },
            nspan,
        ));
        self.cur = saved;
    }

    /// Reads `, size[, align]`. Only a common symbol packs its alignment
    /// exponent into four bits. Zero-filled storage uses section alignment.
    fn macho_size_align(
        &mut self,
        cur: &mut Cursor<'_>,
        span: Span,
        common: bool,
    ) -> Option<(i64, u64)> {
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` and a size");
            return None;
        }
        let e = self.parse_expr(cur)?;
        let size = self.eval_absolute(e, "size")?;
        if size < 0 {
            self.diags.error(span, "the size must not be negative");
            return None;
        }
        let wide = super::Cpu::for_arch(self.target()).is_some_and(super::Cpu::wide);
        if !wide && u32::try_from(size).is_err() {
            self.diags
                .error(span, "the size must fit in a 32-bit Mach-O object");
            return None;
        }
        let mut align = 0;
        if cur.eat_punct(Punct::Comma).is_some() {
            let e = self.parse_expr(cur)?;
            align = self.eval_absolute(e, "alignment")?;
            let max = if common {
                15
            } else if wide {
                63
            } else {
                31
            };
            if !(0..=max).contains(&align) {
                self.diags.error(
                    span,
                    format!(
                        "an alignment of 2^{align} is out of range, expected 2^0 through 2^{max}"
                    ),
                );
                return None;
            }
        }
        Some((size, 1u64 << align))
    }

    /// `.zerofill SEGMENT,SECTION[,symbol,size[,align]]`.
    fn macho_dir_zerofill(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((segment, section)) = self.macho_pair(cur) else {
            return true;
        };
        let id = self.macho_section(&segment, &section, Some((super::S_ZEROFILL, 0, 0)));
        if self.section(id).kind != SectionKind::Nobits {
            self.diags.error(
                span,
                format!("`.zerofill` requires a zero-fill section, but `{segment},{section}` has file contents"),
            );
            return true;
        }
        if cur.eat_punct(Punct::Comma).is_none() {
            return true;
        }
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        let Some((size, align)) = self.macho_size_align(cur, span, false) else {
            return true;
        };
        self.macho_reserve(id, name, nspan, size, align);
        true
    }

    /// `.tbss symbol,size[,align]`: zero-filled space in
    /// `__DATA,__thread_bss`, where the initial value of a thread-local
    /// variable that starts at zero is kept.
    fn macho_dir_tbss(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        let Some((size, align)) = self.macho_size_align(cur, span, false) else {
            return true;
        };
        let id = self.macho_section("__DATA", "__thread_bss", None);
        self.macho_reserve(id, name, nspan, size, align);
        true
    }

    /// `.lcomm symbol,size[,align]`: zero-filled space in `__DATA,__bss`.
    fn macho_dir_lcomm(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        let Some((size, align)) = self.macho_size_align(cur, span, false) else {
            return true;
        };
        let id = self.macho_section("__DATA", "__bss", None);
        self.macho_reserve(id, name, nspan, size, align);
        true
    }

    /// `.comm symbol,size[,align]`, whose alignment Darwin gives as a power
    /// of two.
    fn macho_dir_comm(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        let Some((size, align)) = self.macho_size_align(cur, span, true) else {
            return true;
        };
        let id = self.symbols.intern(name, nspan);
        if !self.prepare_assignment(id, nspan, false) {
            return true;
        }
        let sym = self.symbols.get_mut(id);
        // A Mach-O common is an undefined external with storage
        // requirements. Leave it undefined for `.ifdef` and allow a label
        // or assignment later in this input to supply a definition.
        sym.value = SymbolValue::Undefined;
        sym.def_span = nspan;
        sym.redefinable = false;
        sym.binding = Binding::Global;
        sym.declared = true;
        self.macho.commons.insert(id, (size as u64, align));
        true
    }

    /// `.data_region [jt8|jt16|jt32]`: data, or a jump table, in code.
    fn macho_dir_data_region(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let kind = match cur.peek().ident().map(|n| self.interner.get(n).to_string()) {
            None => 1,
            Some(word) => {
                cur.advance();
                match word.as_str() {
                    "jt8" => 2,
                    "jt16" => 3,
                    "jt32" => 4,
                    _ => {
                        self.diags
                            .error(span, format!("unknown data region kind `{word}`"));
                        return true;
                    }
                }
            }
        };
        if self
            .macho
            .data_regions
            .last()
            .is_some_and(|r| r.end.is_none())
        {
            self.diags.error(
                span,
                "a `.data_region` is already open; end it with `.end_data_region` first",
            );
            return true;
        }
        let start = self.anon_label(span);
        self.macho.data_regions.push(super::DataRegion {
            kind,
            start,
            end: None,
            span,
        });
        true
    }

    /// `.build_version PLATFORM, MAJOR, MINOR[, UPDATE] [sdk_version MAJOR,
    /// MINOR[, UPDATE]]`.
    fn macho_dir_build_version(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let Some(pname) = self.macho_word(cur, "platform name") else {
            return true;
        };
        let Some(platform) = super::deployment::Platform::named(&pname) else {
            self.diags
                .error(span, format!("unknown Mach-O platform `{pname}`"));
            return true;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` and a version");
            return true;
        }
        let Some(minos) = self.macho_version(cur, span) else {
            return true;
        };
        let mut sdk = 0;
        if let Some(n) = cur.peek().ident()
            && self.interner.get(n) == "sdk_version"
        {
            cur.advance();
            let Some(v) = self.macho_version(cur, span) else {
                return true;
            };
            sdk = v;
        }
        self.macho.build_version = Some(BuildVersion {
            command: LC_BUILD_VERSION,
            platform: platform as u32,
            minos,
            sdk,
        });
        true
    }

    /// `.macosx_version_min MAJOR, MINOR[, UPDATE] [sdk_version ...]`, and
    /// the same for iOS, tvOS and watchOS: the deployment target in the
    /// `LC_VERSION_MIN_*` command that came before `LC_BUILD_VERSION`.
    fn macho_dir_version_min(&mut self, cur: &mut Cursor<'_>, span: Span, command: u32) -> bool {
        let Some(minos) = self.macho_version(cur, span) else {
            return true;
        };
        let mut sdk = 0;
        if let Some(n) = cur.peek().ident()
            && self.interner.get(n) == "sdk_version"
        {
            cur.advance();
            let Some(v) = self.macho_version(cur, span) else {
                return true;
            };
            sdk = v;
        }
        self.macho.build_version = Some(BuildVersion {
            command,
            platform: 0,
            minos,
            sdk,
        });
        true
    }

    /// `.loh Kind label1, label2[, label3]` uses the identifiers and arities
    /// from Apple's mach-o/loader.h. The spelling is case-sensitive.
    fn macho_dir_loh(&mut self, cur: &mut Cursor<'_>) -> bool {
        const KINDS: [&str; 8] = [
            "AdrpAdrp",
            "AdrpLdr",
            "AdrpAddLdr",
            "AdrpLdrGotLdr",
            "AdrpAddStr",
            "AdrpLdrGotStr",
            "AdrpAdd",
            "AdrpLdrGot",
        ];
        let tok = cur.advance();
        let kind = match tok.kind {
            TokKind::Int(n @ 1..=8) => Some(n as u8),
            TokKind::Ident(name) => KINDS
                .iter()
                .position(|&kind| kind == self.interner.get(name))
                .map(|i| i as u8 + 1),
            _ => None,
        };
        let Some(kind) = kind else {
            self.diags.error(
                tok.span,
                "expected a linker optimization hint name or number from 1 to 8",
            );
            cur.set_pos(cur.all().len());
            return true;
        };
        let count = if (3..=6).contains(&kind) { 3 } else { 2 };
        let mut labels = Vec::with_capacity(count);
        for i in 0..count {
            if i > 0 && cur.eat_punct(Punct::Comma).is_none() {
                self.diags.error(
                    cur.peek().span,
                    format!("expected {count} comma-separated labels for `.loh`"),
                );
                return true;
            }
            let Some((name, span)) = self.expect_name(cur) else {
                return true;
            };
            labels.push(self.symbols.intern(name, span));
        }
        self.macho
            .linker_hints
            .push(super::LinkerHint { kind, labels });
        true
    }

    /// `.linker_option "word"[, "word"...]`: one `LC_LINKER_OPTION` holding
    /// arguments for the linker, such as `"-lfoo"` or `"-framework", "Bar"`.
    fn macho_dir_linker_option(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let mut words = Vec::new();
        loop {
            let tok = cur.peek();
            let TokKind::Str(i) = tok.kind else {
                self.diags
                    .error(tok.span, "expected a string in `.linker_option`");
                cur.set_pos(cur.all().len());
                return true;
            };
            cur.advance();
            words.push(String::from_utf8_lossy(self.pool.get(i)).into_owned());
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
        if !cur.at_end() {
            self.diags
                .error(span, "expected `,` or the end of the line");
            cur.set_pos(cur.all().len());
            return true;
        }
        self.macho.linker_options.push(words);
        true
    }

    /// `.indirect_symbol name`: the symbol whose address the pointer or stub
    /// that follows stands for, which goes in the indirect symbol table the
    /// `LC_DYSYMTAB` points at.
    fn macho_dir_indirect_symbol(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        let section = self.cur;
        let ty = self.macho.sections.get(&section).map_or(0, |i| i.ty);
        if !matches!(
            ty,
            super::S_NON_LAZY_SYMBOL_POINTERS
                | super::S_LAZY_SYMBOL_POINTERS
                | super::S_THREAD_LOCAL_VARIABLE_POINTERS
                | super::S_SYMBOL_STUBS
        ) {
            self.diags.error(
                span,
                "an indirect symbol belongs in a symbol pointer or stub section, such as \
                 `__DATA,__nl_symbol_ptr`",
            );
            cur.set_pos(cur.all().len());
            return true;
        }
        let Some((name, nspan)) = self.expect_name(cur) else {
            return true;
        };
        if super::is_temporary(self.interner.get(name)) {
            self.diags.error(
                nspan,
                "an indirect symbol has to be one the linker can see, not an \
                 assembler-local label",
            );
            return true;
        }
        self.macho.indirect_symbols.push((section, name));
        true
    }

    /// Settle outstanding common declarations and intern the symbol of
    /// every `.indirect_symbol` once the whole source has been read.
    pub(crate) fn macho_bind_symbols(&mut self) {
        for (id, (size, align)) in std::mem::take(&mut self.macho.commons) {
            let sym = self.symbols.get_mut(id);
            match sym.value {
                SymbolValue::Undefined => {
                    let name = self.interner.get(sym.name);
                    if super::is_temporary(name) {
                        self.diags.error(
                            sym.def_span,
                            format!("undefined assembler-local symbol `{name}`"),
                        );
                    }
                    sym.value = SymbolValue::Common { size, align };
                    sym.ty = SymType::Object;
                }
                SymbolValue::Label { .. } => {
                    // Darwin retains the declaration's alignment bits in
                    // n_desc when a later label supplies the storage.
                    self.macho.symbol_desc.entry(id).or_default().bits |=
                        (align.trailing_zeros() as u16) << 8;
                }
                _ => {}
            }
        }
        // Darwin interns each source reference as it is parsed. Check
        // unresolved L names before expressions such as Lend-Lend fold
        // away, or the writer tries to look up a nonexistent nlist entry.
        // Numbered labels have their own diagnostic in report_undefined_locals.
        for (_, sym) in self.symbols.iter() {
            if !sym.is_defined() && self.interner.get(sym.name).starts_with('L') {
                let name = self.interner.get(sym.name);
                self.diags.error(
                    sym.first_use,
                    format!("undefined assembler-local symbol `{name}`"),
                );
            }
        }
        if self.macho.indirect_symbols.is_empty() {
            return;
        }
        let named = std::mem::take(&mut self.macho.indirect_symbols);
        // llvm-mc creates the symbols of the pointers that are not lazy
        // first, which is what decides the two orders a symbol named by both
        // kinds of pointer could have.
        for lazy_pass in [false, true] {
            for &(section, name) in &named {
                let ty = self.macho.sections.get(&section).map_or(0, |i| i.ty);
                let lazy = matches!(ty, super::S_LAZY_SYMBOL_POINTERS | super::S_SYMBOL_STUBS);
                if lazy != lazy_pass {
                    continue;
                }
                let id = self.symbols.intern(name, Span::DUMMY);
                self.macho.indirect_bound.push((section, id));
            }
        }
        // A section has a single reserved1 index, so its pointers must
        // occupy consecutive slots even if the source reopens the section.
        // Keep the first appearance of each section and its pointer order.
        let bound = &mut self.macho.indirect_bound;
        let mut first = vec![usize::MAX; self.sections.len()];
        for (i, &(section, _)) in bound.iter().enumerate() {
            let slot = &mut first[section.0 as usize];
            *slot = (*slot).min(i);
        }
        bound.sort_by_key(|(section, _)| first[section.0 as usize]);
        self.macho.indirect_symbols = named;
    }

    /// `MAJOR, MINOR[, UPDATE]`, packed as Mach-O stores a version.
    fn macho_version(&mut self, cur: &mut Cursor<'_>, span: Span) -> Option<u32> {
        let mut parts = [0u32; 3];
        for (i, part) in parts.iter_mut().enumerate() {
            if i > 0 && cur.eat_punct(Punct::Comma).is_none() {
                if i == 1 {
                    self.diags.error(span, "expected `,` and a minor version");
                    return None;
                }
                break;
            }
            let e = self.parse_expr(cur)?;
            let v = self.eval_absolute(e, "version number")?;
            let limit = if i == 0 { 0xffff } else { 0xff };
            if !(0..=limit).contains(&v) {
                self.diags
                    .error(span, format!("version number {v} is out of range"));
                return None;
            }
            *part = v as u32;
        }
        Some((parts[0] << 16) | (parts[1] << 8) | parts[2])
    }
}
