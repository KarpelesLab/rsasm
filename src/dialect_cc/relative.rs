//! CC-RH GP and EP offsets. A reference belongs to its base register
//! even when the programmer explicitly supplies a different index.

use super::*;
use crate::expr::{BinOp, ExprKind};

/// Internal expression modifiers. CC-RH writes them as a prefix.
pub(crate) const GP: &str = "ccrh_gp";
pub(crate) const EP: &str = "ccrh_ep";
/// SHF_V850_GPREL on SDATA/SBSS sections.
pub(crate) const GPREL: u64 = 0x1000_0000;
/// Symbol flag for a wide GP access to an external symbol.
pub(crate) const LARGE: u8 = 1;

impl Assembler {
    pub(super) fn ccrh_data_size(&mut self, cur: &mut Cursor<'_>, wide: bool) {
        loop {
            let tok = cur.advance();
            let Some(n) = tok.ident() else {
                self.diags.error(tok.span, "expected a data symbol name");
                return;
            };
            let id = self.symbols.intern(n, tok.span);
            let sym = self.symbols.get_mut(id);
            if wide {
                sym.target_flags |= LARGE;
            } else {
                sym.target_flags &= !LARGE;
            }
            if cur.eat_punct(Punct::Comma).is_none() {
                break;
            }
        }
    }

    /// Resolve a known offset as a difference before layout. This also
    /// handles forward definitions, alignment and differently sized code
    /// preceding the data. Otherwise retain the ABI relocation in ELF.
    pub(crate) fn bind_ccrh_offsets(&mut self) {
        if self.options.dialect != Dialect::CcRh {
            return;
        }
        for i in 0..self.exprs.nodes.len() {
            let node = &self.exprs.nodes[i];
            let ExprKind::Modifier(name, inner) = node.kind else {
                continue;
            };
            let span = node.span;
            let (primary, fallback) = match self.interner.get(name) {
                GP => ("__gp_data", "__gp"),
                EP => ("__ep_data", "__ep"),
                _ => continue,
            };
            if self.eval_ref(inner).is_ok_and(|v| v.is_absolute()) {
                self.diags
                    .error(span, "a register-relative reference must name a label");
                continue;
            }
            let base = [primary, fallback].into_iter().find_map(|name| {
                let id = self.symbols.lookup(self.interner.lookup(name)?)?;
                self.symbols.get(id).is_defined().then_some(id)
            });
            let Some(base) = base else {
                if !self.options.relocatable {
                    self.diags.error(
                        span,
                        format!("define `{primary}` as the base for this offset in flat output"),
                    );
                }
                continue;
            };
            if self.options.relocatable {
                let Some(target) = self.eval_ref(inner).ok().and_then(|v| v.plus) else {
                    continue;
                };
                let Some(section) = self.symbol_section(target) else {
                    continue;
                };
                if self.symbol_section(base) != Some(section) {
                    continue;
                }
            }
            let rhs = self.exprs.alloc(ExprKind::SymId(base), span);
            self.exprs.nodes[i].kind = ExprKind::Binary(BinOp::Sub, inner, rhs);
        }
    }
}
