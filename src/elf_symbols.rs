//! ELF symbol attributes and aliases from GNU assembly.

use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::intern::Name;
use crate::lexer::{Punct, TokKind};
use crate::source::Span;
use crate::symbol::{Binding, SymType, Symbol, SymbolId, SymbolValue, Visibility};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub(crate) struct State {
    /// GNU extensions select ELFOSABI_GNU even for an omitted symbol.
    pub gnu_osabi: bool,
    /// GNU as uses the ordinary binding to choose relocations. A defined
    /// unique object receives STB_GNU_UNIQUE when writing the symbol table.
    pub unique: HashSet<SymbolId>,
    versions: BTreeMap<SymbolId, Versions>,
    /// A renamed symbol keeps its original ID for expressions and relocations.
    pub renamed: HashMap<SymbolId, Name>,
    pub omitted: HashSet<SymbolId>,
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
