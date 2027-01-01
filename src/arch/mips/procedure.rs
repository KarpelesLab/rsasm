//! GNU MIPS procedure descriptors. Each ELF .pdr entry is eight words
//! even under n64, with R_MIPS_32 on the entry point. The function size
//! belongs to its symbol and can depend on layout.

use super::{gp, isa, reg, reloc};
use crate::assembler::Assembler;
use crate::cursor::Cursor;
use crate::expr::{BinOp, ExprKind};
use crate::lexer::Punct;
use crate::output::Format;
use crate::section::{FixupKind, SectionFlags, SectionKind};
use crate::source::Span;
use crate::symbol::{SymType, SymbolId, SymbolValue};

pub(crate) struct Procedure {
    pub(crate) span: Span,
    entry: SymbolId,
    mask: [u32; 2],
    fmask: [u32; 2],
    frame: [u32; 3],
}

impl Assembler {
    pub(crate) fn mips_procedure(
        &mut self,
        name: &str,
        cur: &mut Cursor<'_>,
        span: Span,
    ) -> Option<()> {
        match name {
            ".insn" => {
                // Labels already name full-width MIPS instructions. Only
                // MIPS16 and microMIPS need another marker on the symbol.
                self.arch_state.features |= isa::MODULE_CLOSED;
            }
            ".ent" | ".aent" => {
                let (symbol, at) = self.expect_name(cur)?;
                // The optional legacy procedure number has no ELF field.
                if cur.eat_punct(Punct::Comma).is_some() || !cur.at_end() {
                    self.procedure_word(cur, "procedure number")?;
                }
                if !self.section(self.cur).flags.exec || self.in_absolute {
                    self.diags
                        .warning(span, format!("`{name}` outside a code section"));
                }
                let entry = self.symbols.intern(symbol, at);
                let sym = self.symbols.get_mut(entry);
                if !matches!(sym.ty, SymType::NoType | SymType::Func | SymType::GnuIfunc)
                    || matches!(sym.value, SymbolValue::Common { .. })
                {
                    self.diags
                        .error(at, "MIPS procedure entry must name a function");
                    return None;
                }
                if sym.ty == SymType::NoType {
                    sym.ty = SymType::Func;
                }
                sym.declared = true;
                if name == ".ent" {
                    if let Some(old) = &self.mips_proc {
                        self.diags
                            .warning(old.span, "missing `.end` before the next `.ent`");
                    }
                    gp::reset_procedure(&mut self.arch_state);
                    self.mips_proc = Some(Procedure {
                        span,
                        entry,
                        mask: [0; 2],
                        fmask: [0; 2],
                        frame: [0; 3],
                    });
                }
            }
            ".end" => {
                let entry = if cur.at_end() {
                    None
                } else {
                    let (entry, at) = self.expect_name(cur)?;
                    Some(self.symbols.intern(entry, at))
                };
                gp::reset_procedure(&mut self.arch_state);
                let Some(procedure) = self.mips_proc.take() else {
                    self.diags
                        .warning(span, "MIPS `.end` without a preceding `.ent`");
                    return Some(());
                };
                if let Some(id) = entry {
                    if id != procedure.entry {
                        self.diags
                            .warning(span, "`.end` symbol does not match `.ent` symbol");
                    }
                    let here = self.anon_label(span);
                    let end = self.exprs.alloc(ExprKind::SymId(here), span);
                    let start = self.exprs.alloc(ExprKind::SymId(id), span);
                    let size = self
                        .exprs
                        .alloc(ExprKind::Binary(BinOp::Sub, end, start), span);
                    self.symbols.get_mut(id).size = Some(size);
                } else {
                    self.diags.warning(span, "missing symbol after MIPS `.end`");
                }
                if self.options.format == Format::Elf {
                    self.emit_mips_pdr(procedure, entry, span);
                }
            }
            _ if self.mips_proc.is_none() => {
                self.diags
                    .error(span, format!("`{name}` outside MIPS `.ent`"));
                return None;
            }
            ".frame" => {
                let frame = self.procedure_register(cur)?;
                self.procedure_comma(cur)?;
                let size = self.procedure_word(cur, "frame size")?;
                self.procedure_comma(cur)?;
                let pc = self.procedure_register(cur)?;
                gp::frame_register(&mut self.arch_state, frame);
                self.mips_proc.as_mut()?.frame = [size, frame, pc];
            }
            ".mask" | ".fmask" => {
                let mask = self.procedure_word(cur, "register mask")?;
                self.procedure_comma(cur)?;
                let offset = self.procedure_word(cur, "register save offset")?;
                let proc = self.mips_proc.as_mut()?;
                if name == ".mask" {
                    proc.mask = [mask, offset];
                } else {
                    proc.fmask = [mask, offset];
                }
            }
            _ => unreachable!(),
        }
        Some(())
    }

    fn procedure_comma(&mut self, cur: &mut Cursor<'_>) -> Option<()> {
        if cur.eat_punct(Punct::Comma).is_none() {
            self.diags
                .error(cur.peek().span, "expected `,` between procedure operands");
            return None;
        }
        Some(())
    }

    fn procedure_register(&mut self, cur: &mut Cursor<'_>) -> Option<u32> {
        let tok = cur.advance();
        if let Some(name) = tok.ident()
            && let Some(r) =
                reg::dollar_register(self.interner.get(name), self.arch_state.bits == 64)
            && r.is_gpr()
        {
            return Some(u32::from(r.num));
        }
        self.diags
            .error(tok.span, "expected a MIPS integer register in `.frame`");
        None
    }

    fn procedure_word(&mut self, cur: &mut Cursor<'_>, what: &str) -> Option<u32> {
        let e = self.parse_expr(cur)?;
        let value = self.eval_absolute(e, what)?;
        if !FixupKind::data(4).fits(i128::from(value)) {
            self.diags.error(
                self.exprs.span(e),
                format!("{what} does not fit in 32 bits"),
            );
            return None;
        }
        Some(value as u32)
    }

    fn emit_mips_pdr(&mut self, proc: Procedure, entry: Option<SymbolId>, span: Span) {
        let name = self.interner.intern(".pdr");
        let id =
            self.get_or_create_section(name, SectionKind::Progbits, SectionFlags::default(), 4);
        let endian = self.arch.endian();
        let section = self.section_mut(id);
        if section.kind != SectionKind::Progbits || section.flags != SectionFlags::default() {
            self.diags
                .error(span, "incompatible section attributes for MIPS `.pdr`");
            return;
        }
        section.align = section.align.max(4);
        if let Some(symbol) = entry {
            let addr = self.exprs.alloc(ExprKind::SymId(symbol), span);
            let kind = FixupKind::data(4).with_reloc(reloc::R32);
            self.section_mut(id).emit_fixup(4, addr, kind, span);
        } else {
            self.section_mut(id).emit_bytes(&[0; 4], span);
        }
        let mut bytes = [0; 28];
        let words = proc.mask.into_iter().chain(proc.fmask).chain(proc.frame);
        for (dst, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            endian.write(dst, u64::from(value));
        }
        self.section_mut(id).emit_bytes(&bytes, span);
    }
}
