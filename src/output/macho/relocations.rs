//! What the layout pass records of a fixup it leaves to the linker in a
//! Mach-O object.
//!
//! Resolution itself is decided in `layout` by the atom rules in the parent
//! module; this is the other half, called where an ELF object would build its
//! relocation. It records the reference as the source wrote it, and refuses
//! what Mach-O cannot relocate while the source position is still at hand.

use crate::assembler::{Assembler, Relocation};
use crate::expr::{BinOp, ExprKind, ExprRef};
use crate::reloc::{RelocClass, RelocDesc};
use crate::section::{FixupKind, SectionId};
use crate::source::Span;
use crate::symbol::SymbolValue;

impl Assembler {
    /// Whether the output is a Mach-O object, whose relocations and
    /// resolution follow rules of their own.
    pub(crate) fn macho_object(&self) -> bool {
        self.options.format == crate::output::Format::MachO && self.options.relocatable
    }

    /// The first use was already diagnosed by `macho_bind_symbols` or
    /// `report_undefined_locals`. Skip secondary relocation errors.
    fn macho_missing_local(&self, value: crate::expr::Value) -> bool {
        self.diags.has_errors()
            && [value.plus, value.minus].into_iter().flatten().any(|id| {
                let sym = self.symbols.get(id);
                !sym.is_defined() && super::is_temporary(self.interner.get(sym.name))
            })
    }

    /// Darwin evaluates a symbol assignment with the section layout in
    /// hand. In particular, Clang uses `Lset = Lend - Lbegin` to describe
    /// a DWARF range spanning multiple functions and alignment fragments.
    /// A direct `.long Lend - Lbegin` may still need a relocation pair.
    pub(crate) fn macho_fold_assignments(&mut self) {
        let assignments: Vec<_> = self
            .symbols
            .iter()
            .filter_map(|(id, sym)| {
                if let SymbolValue::Expr(e) = sym.value {
                    Some((id, e))
                } else {
                    None
                }
            })
            .collect();
        for &(_, e) in &assignments {
            if self.find_modifier(e).is_none() {
                self.macho_fold_subtractions(e);
            }
        }
        // An alias can be the only mention of an undefined target. Record
        // that use even if no fixup refers to it, after forward assignments
        // have had a chance to fold their own label differences.
        for (id, e) in assignments {
            let value = match self.eval(e) {
                Ok(v) => v,
                Err(err) => {
                    self.diags.emit(err.into_diagnostic());
                    continue;
                }
            };
            if self.macho_missing_local(value) {
                continue;
            }
            let temporary = super::is_temporary(self.interner.get(self.symbols.get(id).name));
            let problem = if temporary {
                // A private assignment can supply an addend or a pair of
                // relocations directly at its use. It has no nlist entry.
                None
            } else if value.minus.is_some() {
                Some(format!(
                    "a Mach-O symbol cannot hold the unresolved difference defining `{}`",
                    self.display_name(id)
                ))
            } else if let Some(p) = value.plus
                && matches!(
                    self.symbols.get(p).value,
                    SymbolValue::Undefined | SymbolValue::Common { .. }
                )
                && value.addend != 0
            {
                Some(format!(
                    "a Mach-O alias of `{}` cannot have an offset until that symbol is defined",
                    self.display_name(p)
                ))
            } else {
                None
            };
            if let Some(msg) = problem {
                self.diags.error(self.exprs.span(e), msg);
            }
        }
    }

    /// Fold the subexpression as well, so the assignment can scale a
    /// distance or use it as the addend of another symbol.
    fn macho_fold_subtractions(&mut self, e: ExprRef) {
        match self.exprs.get(e).kind {
            ExprKind::Unary(_, arg) => self.macho_fold_subtractions(arg),
            ExprKind::Binary(op, left, right) => {
                self.macho_fold_subtractions(left);
                self.macho_fold_subtractions(right);
                if op == BinOp::Sub
                    && let Ok(value) = self.eval_ref(e)
                    && let (Some(plus), Some(minus)) = (value.plus, value.minus)
                    && let Some(section) = self.symbol_section(plus)
                    && self.symbol_section(minus) == Some(section)
                    && let Some(n) = self.resolve_value(value)
                {
                    self.exprs.set_kind(e, ExprKind::Int(n as u64));
                }
            }
            _ => {}
        }
    }

    /// The relocation that leaves a fixup to the linker in a Mach-O object:
    /// the target and addend as the source wrote them, and what the field
    /// computes. What the entry names and what the field holds depend on the
    /// atoms and addresses of the whole object, so the writer decides both;
    /// see `crate::output::macho`. Empty after reporting why there can be
    /// none.
    pub(crate) fn macho_relocation(
        &mut self,
        e: ExprRef,
        kind: &FixupKind,
        section: SectionId,
        fi: usize,
        at: u64,
        span: Span,
    ) -> Vec<Relocation> {
        let si = section.0 as usize;
        let mut v = match self.eval(e) {
            Ok(v) => v,
            Err(err) => {
                self.diags.emit(err.into_diagnostic());
                return Vec::new();
            }
        };
        if self.macho_missing_local(v) {
            return Vec::new();
        }
        let (arch, out) = (self.frag_arch(si, fi).0, self.target());
        if arch.elf_machine() != out.elf_machine() {
            let msg = format!(
                "this reference, in code for `{}`, needs a relocation, which an object \
                 for `{}` cannot hold",
                arch.name(),
                out.name()
            );
            self.diags.error(span, msg);
            return Vec::new();
        }
        let mut desc = RelocDesc::of(kind);
        if let Some(name) = self.modifier_chain(e) {
            match arch.modifier_class(&name, kind) {
                Some(class) => desc.class = class,
                None => {
                    self.diags.error(
                        span,
                        format!("`@{name}` has no Mach-O relocation in this position"),
                    );
                    return Vec::new();
                }
            }
        }
        let cpu = super::Cpu::for_arch(out);
        let arm64 = cpu == Some(super::Cpu::Arm64);
        let page = matches!(
            desc.class,
            RelocClass::Page | RelocClass::PageOff | RelocClass::GotPage | RelocClass::GotPageOff
        );
        // Darwin writes the page halves of an address as `sym@PAGE` and
        // `sym@PAGEOFF`, and its assemblers take nothing else there.
        if page && self.find_modifier(e).is_none() {
            self.diags.error(
                span,
                "a Mach-O page reference is written `sym@PAGE` and `sym@PAGEOFF`, or \
                 `sym@GOTPAGE` and `sym@GOTPAGEOFF` through the GOT",
            );
            return Vec::new();
        }
        // A page reference to a slot the linker makes -- a GOT entry, or the
        // descriptor of a thread-local variable -- names the slot and
        // nothing in it, so there is nowhere for an offset to go.
        let slot = match desc.class {
            RelocClass::GotPage | RelocClass::GotPageOff => Some("the GOT"),
            RelocClass::ThreadVariablePage | RelocClass::ThreadVariablePageOff => {
                Some("a thread-local variable's descriptor")
            }
            _ => None,
        };
        if let Some(what) = slot.filter(|_| v.addend != 0) {
            self.diags.error(
                span,
                format!("a reference through {what} cannot have an addend"),
            );
            return Vec::new();
        }
        // `sym@GOT - .` is the slot relative to the field: one arm64
        // relocation, where anything else subtracted would need two.
        if arm64
            && desc.class == RelocClass::Got
            && let Some(minus) = v.minus
            && self.symbol_section(minus) == Some(section)
            && self.symbol_addr(minus) == Some(at as i64 + self.section(section).addr as i64)
        {
            v.minus = None;
            desc.pcrel = true;
        }
        // A 32-bit `@TLVP` is read through the PIC base in
        // position-independent code, and its one relocation carries the
        // distance from that base in the field; see `crate::output::macho`.
        let tlvp_pic = cpu == Some(super::Cpu::I386) && desc.class == RelocClass::ThreadVariable;
        if desc.class != RelocClass::Plain
            && desc.class != RelocClass::SignExtended
            && !tlvp_pic
            && v.minus.is_some()
        {
            self.diags.error(
                span,
                "a relocation through a modifier cannot also subtract a symbol",
            );
            return Vec::new();
        }
        match (v.plus, v.minus) {
            (Some(_), Some(minus)) => {
                // A pair names both symbols. On x86-64 neither may be left
                // to another object, and on arm64 only the one added may;
                // llvm-mc refuses the same.
                let plus = v.plus.expect("matched");
                for s in [plus, minus] {
                    if arm64 && s == plus {
                        continue;
                    }
                    if !self.symbols.get(s).is_defined() {
                        let name = self.display_name(s);
                        self.diags.error(
                            span,
                            format!(
                                "`{name}` is undefined, and a Mach-O relocation can only \
                                 subtract symbols defined in the object"
                            ),
                        );
                        return Vec::new();
                    }
                }
                if kind.pcrel {
                    self.diags.error(
                        span,
                        "a difference of two symbols cannot be relocated PC-relative",
                    );
                    return Vec::new();
                }
                desc.subtrahend = Some(minus);
            }
            (Some(_), None) => {}
            _ => {
                self.diags.error(
                    span,
                    "a Mach-O relocation has to name a symbol, and this value has none",
                );
                return Vec::new();
            }
        }
        // A symbol an FDE points at is a value the writer works out itself on
        // x86-64, as long as this object defines it; one it does not define is
        // an ordinary reference.
        #[cfg(feature = "arm")]
        if cpu == Some(super::Cpu::Arm) && desc.class == RelocClass::Got && kind.pcrel {
            // The CIE personality field on ARMv7 also uses a SECTDIFF.
            desc.class = RelocClass::FrameSymbol;
        }
        let resolved = desc.class == RelocClass::FrameSymbol
            && cpu.is_some_and(super::Cpu::resolves_frame_address)
            && v.plus.is_some_and(|s| self.symbols.get(s).is_defined());
        if desc.class == RelocClass::FrameSymbol && !resolved {
            desc.class = RelocClass::Plain;
        }
        let r = Relocation {
            section,
            offset: at,
            symbol: v.plus,
            addend: v.addend,
            kind: kind.reloc,
            desc,
        };
        if resolved {
            for s in [v.plus, v.minus].into_iter().flatten() {
                self.symbols.get_mut(s).used = true;
            }
            return vec![r];
        }
        if let Some(cpu) = cpu
            && super::reloc_type(cpu, &r).is_none()
        {
            let msg = match (desc.class, desc.pcrel) {
                (RelocClass::AddressGroup, _) => {
                    "a Mach-O object has no relocation for one 16-bit group of an address; \
                     Darwin builds an address out of `sym@PAGE` and `sym@PAGEOFF`"
                        .to_string()
                }
                (RelocClass::ThreadLocal, _) => {
                    "a Mach-O object has no relocation for ELF's thread-local access models, \
                     which Darwin replaces with a descriptor for each thread-local variable"
                        .to_string()
                }
                (RelocClass::Got, _) if cpu == super::Cpu::I386 => {
                    "a 32-bit Mach-O object has no relocation for a GOT entry, which is \
                     what Darwin's CIE names its personality routine through; llvm-mc \
                     writes the distance to the routine itself there, and refuses that \
                     for a routine the object does not define"
                        .to_string()
                }
                (RelocClass::SignExtended, _) => {
                    "a 64-bit Mach-O object has no relocation for a 32-bit absolute \
                     address; address the symbol RIP-relative"
                        .to_string()
                }
                (class, pcrel) => {
                    let what = match (class, pcrel) {
                        (RelocClass::Plain, true) => "PC-relative ",
                        (RelocClass::Plain, false) => "",
                        (RelocClass::Branch, _) => "branch ",
                        _ => "GOT or page ",
                    };
                    format!(
                        "a {}-byte {what}reference to another atom or object has no Mach-O \
                         relocation; the target has to be an assembler-local label in the \
                         same atom",
                        desc.size
                    )
                }
            };
            self.diags.error(span, msg);
            return Vec::new();
        }
        for s in [v.plus, v.minus].into_iter().flatten() {
            self.symbols.get_mut(s).used = true;
        }
        vec![r]
    }
}
