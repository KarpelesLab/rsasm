//! ELF symbol attributes, aliases and metadata from GNU assembly.

use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::ExprKind;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind};
use crate::section::{FragKind, Fragment, SectionFlags, SectionKind};
use crate::source::Span;
use crate::symbol::{Binding, SymType, Symbol, SymbolId, SymbolValue, Visibility};
use std::collections::{BTreeMap, HashMap, HashSet};

/// V9 ELF register declarations are distinct from ordinary symbols.
/// Two scratch registers can both have the empty string as their name.
#[cfg(feature = "sparc")]
#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum SparcRegister {
    Ignore,
    Scratch,
    Named(Name),
}

#[derive(Default)]
pub(crate) struct State {
    /// GNU extensions select ELFOSABI_GNU even for an omitted symbol.
    pub gnu_osabi: bool,
    #[cfg(feature = "sparc")]
    pub sparc_registers: BTreeMap<u8, SparcRegister>,
    #[cfg(feature = "powerpc")]
    pub ppc_abi: Option<u32>,
    #[cfg(feature = "powerpc")]
    pub ppc_entries: BTreeMap<SymbolId, crate::expr::ExprRef>,
    /// GNU as uses the ordinary binding to choose relocations. A defined
    /// unique object receives STB_GNU_UNIQUE when writing the symbol table.
    pub unique: HashSet<SymbolId>,
    /// Tentative definitions using the x86-64 large code model.
    pub large_common: HashSet<SymbolId>,
    versions: BTreeMap<SymbolId, Versions>,
    weakrefs: HashMap<SymbolId, SymbolId>,
    /// A renamed symbol keeps its original ID for expressions and relocations.
    pub renamed: HashMap<SymbolId, Name>,
    pub omitted: HashSet<SymbolId>,
    /// File names can repeat and never participate in symbol lookup.
    /// Each entry precedes the local symbols that belong to that file.
    pub files: Vec<(usize, String)>,
    has_ident: bool,
}

impl State {
    pub(crate) fn is_weak_target(&self, id: SymbolId) -> bool {
        self.weakrefs.values().any(|&t| t == id)
    }

    /// Every insertion checks for cycles. Shorten the path as we follow
    /// it, including when later directives extend a forward chain.
    fn weak_target(&mut self, mut id: SymbolId) -> SymbolId {
        while let Some(&next) = self.weakrefs.get(&id) {
            if let Some(&after) = self.weakrefs.get(&next) {
                self.weakrefs.insert(id, after);
            }
            id = next;
        }
        id
    }
}

#[derive(Default, PartialEq)]
enum Original {
    #[default]
    Keep,
    Local,
    Hidden,
    Remove,
}

#[derive(Default)]
struct Versions {
    names: Vec<Name>,
    default_version: bool,
    rename: bool,
    original: Original,
    span: Span,
}

impl SymType {
    /// GAS copies function and object attributes onto an alias. The GNU
    /// indirect-function attribute wins even on an alias marked STT_FUNC,
    /// as in Clang's target_clones output.
    pub(crate) fn inherit_elf_type(self, source: Self) -> Self {
        match (self, source) {
            (Self::GnuIfunc, _) | (_, Self::GnuIfunc) => Self::GnuIfunc,
            (_, Self::Func) => Self::Func,
            (Self::NoType, Self::Object | Self::Tls) => Self::Object,
            _ => self,
        }
    }
}

impl Assembler {
    #[cfg(feature = "sparc")]
    pub(crate) fn dir_sparc_register(&mut self, cur: &mut Cursor<'_>, span: Span) {
        if self.target().elf_machine() != 43 || self.options.format != crate::output::Format::Elf {
            self.diags.error(span, "`.register` requires SPARC V9 ELF");
            return;
        }
        let reg = if cur.eat_punct(Punct::Percent).is_some() {
            cur.peek().ident().and_then(|n| {
                match self.interner.get(n).to_ascii_lowercase().as_str() {
                    "g2" => Some(2),
                    "g3" => Some(3),
                    "g6" => Some(6),
                    "g7" => Some(7),
                    _ => None,
                }
            })
        } else {
            None
        };
        let Some(reg) = reg else {
            self.diags
                .error(cur.peek().span, "expected %g2, %g3, %g6 or %g7");
            return;
        };
        cur.advance();
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(
                cur.peek().span,
                "expected a comma after the global register",
            );
            return;
        }
        let special = cur.eat_punct(Punct::Hash).is_some();
        let Some((name, at)) = self.expect_name(cur) else {
            return;
        };
        let declaration = if special {
            match self.interner.get(name) {
                "scratch" => SparcRegister::Scratch,
                "ignore" => SparcRegister::Ignore,
                _ => {
                    self.diags
                        .error(at, "expected `#scratch`, `#ignore` or a register symbol");
                    return;
                }
            }
        } else {
            SparcRegister::Named(name)
        };
        let uses = &mut self.elf_symbols.sparc_registers;
        if uses.get(&reg).is_some_and(|old| *old != declaration) {
            self.diags
                .error(at, format!("conflicting declarations for %g{reg}"));
        } else if matches!(declaration, SparcRegister::Named(_))
            && uses
                .iter()
                .any(|(&number, &other)| number != reg && other == declaration)
        {
            self.diags
                .error(at, "this name already denotes another register");
        } else {
            uses.insert(reg, declaration);
        }
    }

    pub(crate) fn dir_elf_file(&mut self, cur: &mut Cursor<'_>) {
        let Some(bytes) = self.expect_string(cur, "file name") else {
            return;
        };
        let name = bytes.split(|&b| b == 0).next().unwrap_or_default();
        let before = if self.elf_symbols.files.is_empty() {
            0
        } else {
            self.symbols.len()
        };
        self.elf_symbols
            .files
            .push((before, String::from_utf8_lossy(name).into_owned()));
    }

    /// Emit directly into the metadata section, leaving the current and
    /// previous sections and any pending .loc untouched.
    pub(crate) fn dir_elf_ident(&mut self, cur: &mut Cursor<'_>, span: Span) {
        let name = self.interner.intern(".comment");
        let flags = SectionFlags {
            merge: true,
            strings: true,
            ..Default::default()
        };
        let id = self.get_or_create_section(name, SectionKind::Progbits, flags, 1);
        if !self.elf_symbols.has_ident {
            self.elf_symbols.has_ident = true;
            let section = self.section_mut(id);
            section.flags = flags;
            section.entsize = 1;
            section.emit_bytes(&[0], span);
        }
        while !cur.at_end() {
            let Some(mut bytes) = self.expect_string(cur, "literal") else {
                return;
            };
            while let TokKind::Str(i) = cur.peek().kind {
                bytes.extend_from_slice(self.pool.get(i));
                cur.advance();
            }
            bytes.push(0);
            self.section_mut(id).emit_bytes(&bytes, span);
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
    }

    pub(crate) fn dir_elf_version(&mut self, cur: &mut Cursor<'_>, span: Span) {
        let tok = cur.advance();
        // GNU as copies the literal spelling of escapes into the note.
        let raw = self.sm.span_text(tok.span).as_bytes();
        let (TokKind::Str(_), [b'"', name @ .., b'"']) = (tok.kind, raw) else {
            self.diags
                .error(tok.span, "expected a quoted version string");
            return;
        };
        let endian = self.arch.endian();
        // The name size includes the terminator and excludes padding.
        let mut note = endian.bytes(name.len() as u64 + 1, 4);
        note.extend_from_slice(&[0; 4]); // no descriptor
        note.extend(endian.bytes(1, 4)); // NT_VERSION
        note.extend_from_slice(name);
        note.push(0);
        let name = self.interner.intern(".note");
        let id = self.get_or_create_section(name, SectionKind::Note, SectionFlags::default(), 4);
        let section = self.section_mut(id);
        section.align = section.align.max(4);
        section.emit_bytes(&note, span);
        section.push(Fragment::new(
            FragKind::Align {
                align: 4,
                fill: vec![0],
                max_skip: None,
                pad: 0,
                nop_state: None,
            },
            span,
        ));
    }

    pub(crate) fn dir_weakref(&mut self, cur: &mut Cursor<'_>) {
        let Some((name, span)) = self.expect_name(cur) else {
            return;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` after the symbol name");
            return;
        }
        let Some((target, at)) = self.expect_name(cur) else {
            return;
        };
        let alias = self.symbols.intern(name, span);
        if !self.prepare_assignment(alias, span, false) {
            return;
        }
        let target = self.symbols.intern(target, at);
        let target = self.elf_symbols.weak_target(target);
        if alias == target {
            self.diags.error(at, "cycle in `.weakref` aliases");
            return;
        }
        self.elf_symbols.weakrefs.insert(alias, target);
        self.elf_symbols.omitted.insert(alias);
        // The alias is defined for .ifdef and cannot be defined again.
        // Use an ID so the definition itself isn't a direct reference.
        let sym = self.symbols.get_mut(alias);
        sym.value = SymbolValue::Expr(self.exprs.alloc(ExprKind::SymId(target), at));
        // Keep the reference indirect even for a target already defined.
        // In particular, an x86 call must not treat the alias as a label.
        sym.size_from = Some(target);
        sym.def_span = span;
        sym.redefinable = false;
        self.symbols.mark_defined(alias);
    }

    /// Rewrite all uses, including forward references, before relaxation.
    /// An explicitly declared or directly named target retains its normal
    /// binding. Only references through weak aliases imply STB_WEAK.
    pub(crate) fn bind_elf_weakrefs(&mut self) {
        if self.elf_symbols.weakrefs.is_empty() {
            return;
        }
        let mut candidates = HashSet::new();
        let aliases: Vec<_> = self.elf_symbols.weakrefs.keys().copied().collect();
        for alias in aliases {
            let target = self.elf_symbols.weak_target(alias);
            self.elf_symbols.weakrefs.insert(alias, target);
            self.symbols.get_mut(alias).size_from = Some(target);
            if let SymbolValue::Expr(e) = self.symbols.get(alias).value {
                self.exprs.set_kind(e, ExprKind::SymId(target));
            }
            let sym = self.symbols.get(target);
            if !sym.is_defined()
                && !sym.declared
                && sym.binding == Binding::Local
                && !self.elf_symbols.versions.contains_key(&target)
            {
                candidates.insert(target);
            }
        }
        for node in &mut self.exprs.nodes {
            let id = match node.kind {
                ExprKind::Sym(name) => {
                    let Some(id) = self.symbols.lookup(name) else {
                        continue;
                    };
                    candidates.remove(&id);
                    id
                }
                ExprKind::SymId(id) => id,
                _ => continue,
            };
            if let Some(&target) = self.elf_symbols.weakrefs.get(&id) {
                node.kind = ExprKind::SymId(target);
            }
        }
        for id in &mut self.addrsig.symbols {
            if let Some(&target) = self.elf_symbols.weakrefs.get(id) {
                *id = target;
            }
        }
        for target in candidates {
            self.symbols.get_mut(target).binding = Binding::Weak;
        }
    }

    /// The number of '@' characters selects an alias, a default version
    /// or a conditional rename. Which ones are legal depends on whether
    /// the symbol has a definition when the input ends.
    pub(crate) fn dir_symver(&mut self, cur: &mut Cursor<'_>) {
        let Some((name, span)) = self.expect_name(cur) else {
            return;
        };
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags.error(span, "expected `,` after the symbol name");
            return;
        }
        let tok = cur.advance();
        let mut version = match tok.kind {
            TokKind::Ident(n) => self.interner.get(n).to_owned(),
            TokKind::Str(i) => String::from_utf8_lossy(self.pool.get(i)).into_owned(),
            _ => {
                self.diags
                    .error(tok.span, "expected a versioned symbol name");
                return;
            }
        };
        // GAS also allows spaces around the separator.
        if !version.contains('@') || version.ends_with('@') {
            while cur.eat_punct(Punct::At).is_some() {
                version.push('@');
            }
            if version.ends_with('@')
                && matches!(
                    cur.peek().kind,
                    TokKind::Ident(_) | TokKind::Int(_) | TokKind::BadNumber(_)
                )
            {
                version.push_str(self.sm.span_text(cur.advance().span));
            }
        }
        let Some((base, suffix)) = version.split_once('@') else {
            self.diags
                .error(tok.span, "expected `@` in versioned symbol name");
            return;
        };
        let count = 1 + suffix.bytes().take_while(|&b| b == b'@').count();
        if base.is_empty() || count > 3 || version.contains('\0') {
            self.diags.error(tok.span, "invalid versioned symbol name");
            return;
        }
        let original = if cur.eat_punct(Punct::Comma).is_some() {
            let Some((action, at)) = self.expect_name(cur) else {
                return;
            };
            match self.interner.get(action) {
                "local" => Original::Local,
                "hidden" => Original::Hidden,
                "remove" => Original::Remove,
                _ => {
                    self.diags
                        .error(at, "expected `local`, `hidden` or `remove`");
                    return;
                }
            }
        } else {
            Original::Keep
        };
        let id = self.symbols.intern(name, span);
        let versions = self.elf_symbols.versions.entry(id).or_default();
        let version = self.interner.intern(&version);
        if original != Original::Keep {
            versions.original = original;
        }
        if versions.names.contains(&version) {
            return;
        }
        if count == 3 && versions.rename {
            self.diags
                .error(tok.span, "only one version name with `@@@` is allowed");
            return;
        }
        versions.names.push(version);
        versions.default_version |= count == 2;
        versions.rename |= count == 3;
        versions.span = tok.span;
    }

    /// Apply .symver after relocation selection. A global definition made
    /// local or hidden by .symver still needs the original relocations.
    pub(crate) fn bind_elf_versions(&mut self) {
        if self.elf_symbols.versions.is_empty() {
            return;
        }
        let named: HashSet<_> = self.relocs.iter().filter_map(|r| r.symbol).collect();
        for (id, versions) in std::mem::take(&mut self.elf_symbols.versions) {
            let source = self.symbols.get(id);
            let span = versions.span;
            let name = self.interner.get(source.name);
            let defined = match source.value {
                SymbolValue::Register(_) => {
                    self.diags
                        .error(span, "a register alias cannot be versioned");
                    continue;
                }
                SymbolValue::Common { .. } => {
                    self.diags
                        .error(span, format!("common symbol `{name}` cannot be versioned"));
                    continue;
                }
                SymbolValue::Undefined => false,
                SymbolValue::Expr(e) => {
                    self.symbol_number(id).is_some() || self.placement_free_value(e).is_some()
                }
                SymbolValue::Label { .. } => true,
            };
            let Some(&version) = versions.names.last() else {
                continue;
            };
            if !defined {
                if versions.names.len() > 1 {
                    self.diags.error(
                        span,
                        format!("multiple versions for undefined symbol `{name}`"),
                    );
                    continue;
                }
                if versions.default_version {
                    self.diags.error(
                        span,
                        format!("default version for undefined symbol `{name}`"),
                    );
                    continue;
                }
                if !source.used && !named.contains(&id) {
                    self.elf_symbols.omitted.insert(id);
                    continue;
                }
            }
            if versions.rename {
                let at = if defined { "@@" } else { "@" };
                let version = self.interner.get(version).replacen("@@@", at, 1);
                self.elf_symbols
                    .renamed
                    .insert(id, self.interner.intern(&version));
                continue;
            }
            if !defined || (versions.original == Original::Remove && versions.names.len() == 1) {
                self.elf_symbols.unique.remove(&id);
                self.elf_symbols.renamed.insert(id, version);
                continue;
            }
            if versions.original == Original::Remove && named.contains(&id) {
                self.diags.error(
                    span,
                    format!("cannot relocate removed symbol `{name}` with multiple versions"),
                );
                continue;
            }
            let source = source.clone();
            for name in versions.names.into_iter().rev() {
                let alias = self.symbols.intern(name, span);
                *self.symbols.get_mut(alias) = Symbol {
                    name,
                    ..source.clone()
                };
            }
            let sym = self.symbols.get_mut(id);
            match versions.original {
                Original::Local if sym.binding != Binding::Weak => {
                    sym.binding = Binding::Local;
                    self.elf_symbols.unique.remove(&id);
                }
                Original::Hidden => sym.visibility = Visibility::Hidden,
                Original::Remove => {
                    self.elf_symbols.omitted.insert(id);
                }
                _ => {}
            }
        }
    }

    /// Forward aliases inherit a later definition's type before relaxation
    /// so a branch to an IFUNC cannot become a branch to its resolver.
    pub(crate) fn bind_elf_aliases(&mut self) {
        for i in 0..self.symbols.len() {
            let id = SymbolId(i as u32);
            let Some(mut source) = self.symbols.get(id).size_from else {
                continue;
            };
            // As in symbol_size, bound the walk for cyclic assignments.
            for _ in 0..64 {
                let from = self.symbols.get(source);
                let (ty, next) = (from.ty, from.size_from);
                let alias = self.symbols.get_mut(id);
                alias.ty = alias.ty.inherit_elf_type(ty);
                let Some(next) = next else { break };
                source = next;
            }
        }
    }
}
