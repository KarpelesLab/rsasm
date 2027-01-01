//! ELF symbol attributes and aliases from GNU assembly.

use crate::assembler::Assembler;
use crate::symbol::{SymType, SymbolId};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct State {
    /// GNU extensions select ELFOSABI_GNU even for an omitted symbol.
    pub gnu_osabi: bool,
    /// GNU as uses the ordinary binding to choose relocations. A defined
    /// unique object receives STB_GNU_UNIQUE when writing the symbol table.
    pub unique: HashSet<SymbolId>,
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
