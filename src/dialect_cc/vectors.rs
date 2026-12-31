//! Interrupt vector entries, following the split section convention
//! of Renesas rlink's -split_vect option (CC-RL §5.2.6, CC-RX §5.2.2).

use super::*;

impl Assembler {
    /// CC-RL `handler .VECTOR address` or CC-RX `.RVECTOR number,handler`.
    /// Emit directly into the new section without disturbing the current
    /// section, its labels, or the return point for a section switch.
    pub(super) fn cc_vector(&mut self, stmt: &Statement, cur: &mut Cursor<'_>) {
        let rx = self.options.dialect == Dialect::CcRx;
        let Some(e) = self.parse_expr(cur) else {
            cur.set_pos(cur.all().len());
            return;
        };
        let Some(n) = self.eval_absolute(e, "interrupt vector") else {
            return;
        };
        let target = if rx {
            if cur.eat_punct(Punct::Comma).is_none() {
                self.diags
                    .error(stmt.span, "expected `,` and a vector handler name");
                return;
            }
            let tok = cur.advance();
            tok.ident().map(|name| (name, tok.span))
        } else {
            stmt.symbol
        };
        let Some((name, span)) = target else {
            self.diags
                .error(stmt.span, "expected a vector handler name");
            return;
        };
        let (section, size, relocation) = match (rx, self.arch.name()) {
            (true, "rx") => {
                if !(0..=255).contains(&n) {
                    self.diags
                        .error(self.exprs.span(e), "vector number must be in 0 to 255");
                    return;
                }
                // R_RX_DIR32, an absolute 32-bit handler address.
                (format!("C$VECT{n}"), 4, 0x01)
            }
            (false, "rl78") => {
                if !(0..=0x7e).contains(&n) || n % 2 != 0 {
                    self.diags.error(
                        self.exprs.span(e),
                        "vector address must be even and in 0 to 0x7e",
                    );
                    return;
                }
                // The unsigned code address of GNU as's .short %code(handler).
                (format!(".vect{n:X}"), 2, 0x04) // R_RL78_DIR16U
            }
            _ => {
                self.diags
                    .error(stmt.span, "this target does not support this vector table");
                return;
            }
        };
        if !self.options.relocatable || self.options.format != crate::output::Format::Elf {
            self.diags.error(
                stmt.span,
                "interrupt vector sections require an ELF object and linker placement",
            );
            return;
        }
        let sec_name = self.interner.intern(&section);
        if self.sections.iter().any(|s| s.name == sec_name) {
            self.diags.error(
                stmt.span,
                format!("interrupt vector section `{section}` already exists"),
            );
            return;
        }
        let id = self.get_or_create_section(
            sec_name,
            SectionKind::Progbits,
            SectionFlags::rodata(),
            size.into(),
        );
        let sym = self.symbols.intern(name, span);
        self.symbols.get_mut(sym).used = true;
        let handler = self.exprs.alloc(crate::expr::ExprKind::SymId(sym), span);
        let kind = crate::section::FixupKind::data(size)
            .with_reloc(relocation)
            .with_limits(0, (1_i64 << (8 * size)) - 1);
        self.section_mut(id).emit_fixup(size, handler, kind, span);
        self.cc_vectors.push((id, sym, span));
    }

    /// CC-RX requires the symbol to be defined within this file but
    /// permits a forward reference. CC-RL also allows an external function.
    pub(crate) fn check_cc_vectors(&mut self) {
        if self.options.dialect == Dialect::CcRx {
            for &(_, id, span) in &self.cc_vectors {
                let sym = self.symbols.get(id);
                if !sym.is_defined() {
                    let name = self.interner.get(sym.name);
                    self.diags.error(
                        span,
                        format!("`.RVECTOR` handler `{name}` must be defined in this file"),
                    );
                }
            }
        }
    }
}
