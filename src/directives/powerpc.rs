//! PowerPC ELF table-of-contents entries and ELFv2 function metadata.

use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::{BinOp, ExprKind, ExprRef};
use crate::lexer::Punct;
use crate::output::Format;
use crate::section::{FragKind, Fragment};
use crate::source::Span;
use crate::symbol::SymbolValue;

impl Assembler {
    pub(super) fn ppc_abi(&mut self, cur: &mut Cursor<'_>, span: Span, local: bool) -> bool {
        if self.options.format != Format::Elf || self.target().elf_machine() != 21 {
            self.diags
                .error(span, "this directive requires PowerPC64 ELF");
            return true;
        }
        if local {
            let Some((name, at)) = self.expect_name(cur) else {
                return true;
            };
            if cur.eat_punct(Punct::Comma).is_none() {
                self.diags
                    .error(span, "expected an offset after the function name");
                return true;
            }
            let Some(e) = self.parse_expr(cur) else {
                return true;
            };
            if self.elf_symbols.ppc_abi == Some(1) {
                self.diags.error(span, "`.localentry` requires ELFv2");
                return true;
            }
            self.elf_symbols.ppc_abi = Some(2);
            let id = self.symbols.intern(name, at);
            self.symbols.get_mut(id).declared = true;
            self.elf_symbols.ppc_entries.insert(id, e);
        } else if let Some(n) = self
            .parse_expr(cur)
            .and_then(|e| self.eval_absolute(e, "PowerPC ABI version"))
        {
            if !(0..=2).contains(&n) {
                self.diags
                    .error(span, "PowerPC ABI version must be 0, 1 or 2");
            } else if n != 2 && !self.elf_symbols.ppc_entries.is_empty() {
                self.diags.error(span, "`.localentry` requires ELFv2");
            } else {
                self.elf_symbols.ppc_abi = Some(n as u32);
            }
        }
        true
    }

    /// ELFv1 §§3.2.5 and 4.5. The second doubleword of a function
    /// descriptor asks for the TOC base selected by the linker. The
    /// spelling .TOC. in this field introduces no undefined symbol.
    pub(super) fn ppc_tocbase(&mut self, size: u8, e: ExprRef) {
        let span = self.exprs.span(e);
        if self.options.format != Format::Elf || !self.options.relocatable || size != 8 {
            self.diags
                .error(span, "`@tocbase` needs an eight-byte PowerPC64 ELF field");
            return;
        }
        let Some(addend) = self.ppc_toc_addend(e) else {
            self.diags.error(
                span,
                "expected `.TOC.@tocbase` with an optional constant addend",
            );
            return;
        };
        let expr = self.exprs.int(addend as u64, span);
        let kind = crate::section::FixupKind::data(size)
            .with_reloc(crate::arch::powerpc::reloc::TOC_BASE)
            .relocated_in_objects();
        self.cur_section().emit_fixup(size, expr, kind, span);
    }

    fn ppc_toc_addend(&self, mut e: ExprRef) -> Option<i64> {
        let mut addend = 0i64;
        loop {
            e = match self.exprs.get(e).kind {
                ExprKind::Modifier(n, inner) if self.interner.get(n) == "tocbase" => inner,
                ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub), base, offset)
                    if self.find_modifier(offset).is_none() =>
                {
                    let offset = self.eval_ref(offset).ok()?.as_abs()?;
                    addend = if op == BinOp::Add {
                        addend.wrapping_add(offset)
                    } else {
                        addend.wrapping_sub(offset)
                    };
                    base
                }
                ExprKind::Sym(n) if self.interner.get(n) == ".TOC." => return Some(addend),
                _ => return None,
            }
        }
    }

    /// The XCOFF name and storage mapping class introduce an ELF .tc
    /// entry but do not define a second symbol. A label before .tc
    /// retains its position before the automatic pointer alignment.
    pub(super) fn ppc_tc(&mut self, cur: &mut Cursor<'_>, span: Span) -> bool {
        if self.expect_name(cur).is_none() {
            return true;
        }
        if cur.eat_punct(Punct::LBracket).is_some()
            && (self.expect_name(cur).is_none() || cur.eat_punct(Punct::RBracket).is_none())
        {
            self.diags
                .error(span, "expected a storage mapping class and closing `]`");
            return true;
        }
        if cur.eat_punct(Punct::Comma).is_none() || cur.at_end() {
            self.diags
                .error(span, "expected a value after the TOC entry name");
            return true;
        }
        let width = self.arch.pointer_bytes(&self.arch_state);
        if !self.in_absolute {
            let align = u64::from(width);
            let section = self.cur_section();
            section.align = section.align.max(align);
            section.push(Fragment::new(
                FragKind::Align {
                    align,
                    fill: vec![0],
                    max_skip: None,
                    pad: 0,
                    nop_state: None,
                },
                span,
            ));
        }
        self.dir_data(cur, width, span, false, ".tc")
    }

    /// ELFv2 chapter 3, "Symbol Table". The offset may include alignment
    /// or forward labels, so read it from the settled layout. Values zero
    /// and one describe single-entry functions with different r2 rules.
    pub(crate) fn finish_ppc_entries(&mut self) {
        if self.elf_symbols.ppc_entries.is_empty() {
            return;
        }
        let explicit = std::mem::take(&mut self.elf_symbols.ppc_entries);
        for (&id, &e) in &explicit {
            let Some(value) = self.eval_absolute_quiet(e) else {
                self.diags.error(
                    self.exprs.span(e),
                    "`.localentry` offset must be a constant",
                );
                continue;
            };
            let code = match value {
                0 | 1 => value as u8,
                4 | 8 | 16 | 32 | 64 => value.trailing_zeros() as u8,
                _ => {
                    self.diags.error(
                        self.exprs.span(e),
                        "`.localentry` requires 0, 1, 4, 8, 16, 32 or 64",
                    );
                    continue;
                }
            };
            self.symbols.get_mut(id).target_flags = code << 5;
        }
        // A plain alias has the same global and local entry points. An
        // alias with a displacement need not even point at the prologue.
        for i in 0..self.symbols.len() {
            let id = crate::symbol::SymbolId(i as u32);
            if let SymbolValue::Expr(e) = self.symbols.get(id).value
                && !explicit.contains_key(&id)
                && let Ok(v) = self.eval_ref(e)
                && v.addend == 0
                && v.minus.is_none()
                && let Some(target) = v.plus
            {
                self.symbols.get_mut(id).target_flags = self.symbols.get(target).target_flags;
            }
        }
    }
}
