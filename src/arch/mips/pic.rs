//! MIPS small-GOT address and call macros. The symbol's binding determines
//! whether the GOT holds its address or its page. It can change after the
//! use, so layout picks the expansion after reading all symbol definitions.

use super::encode::{Args, Words, field_imm16, got_fixup, imm, rd, rs, rt};
use super::operand::{Imm, RelocMods};
use super::reg::{self, Reg};
use super::{FEATURE_NOAT, Mips, abi, gp, pseudo, reloc};
use crate::arch::AsmCtx;
use crate::expr::{BinOp, ExprKind, ExprRef};
use crate::section::{FixupKind, RelocSymbol, Variant};

const LW: u32 = 0x23 << 26;
const LD: u32 = 0x37 << 26;
const LUI: u32 = 0x0f << 26;
const ADDIU: u32 = 0x09 << 26;
const DADDIU: u32 = 0x19 << 26;
const ADDU: u32 = 0x21;
const DADDU: u32 = 0x2d;
const JR: u32 = 8;
const JALR: u32 = 9;

fn signed16(n: i64) -> bool {
    (-0x8000..=0x7fff).contains(&n)
}

/// A global symbol's address fills a GOT entry. Add any offset to the
/// loaded address, even for a symbol that is as yet undefined.
fn symbol_addend(cx: &mut AsmCtx<'_>, v: Imm) -> Option<(ExprRef, i64)> {
    let mut expr = v.expr;
    let mut addend = 0i64;
    loop {
        match cx.exprs.get(expr).kind {
            ExprKind::Sym(_) | ExprKind::SymId(_) | ExprKind::LocalRef(..) | ExprKind::Here => {
                return Some((expr, addend));
            }
            ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub), l, r) => {
                if let Some(n) = cx.constant(r) {
                    expr = l;
                    addend = if op == BinOp::Add {
                        addend.wrapping_add(n)
                    } else {
                        addend.wrapping_sub(n)
                    };
                    continue;
                }
                if op == BinOp::Add
                    && let Some(n) = cx.constant(l)
                {
                    expr = r;
                    addend = addend.wrapping_add(n);
                    continue;
                }
            }
            _ => {}
        }
        cx.error(
            v.span,
            "a PIC address needs a symbol with an optional constant addend",
        );
        return None;
    }
}

/// Layout only tests the first (shortest) form, using its first GOT
/// relocation to check the symbol. Equal-size forms may differ in relocation.
fn alternatives(local: Variant, global: Variant) -> Vec<Variant> {
    let local_first = local.bytes.len() <= global.bytes.len();
    let (mut first, last) = if local_first {
        (local, global)
    } else {
        (global, local)
    };
    first.fixups[0].kind.variant_for_local = Some(local_first);
    vec![first, last]
}

fn scratch(cx: &mut AsmCtx<'_>, a: &Args<'_>) -> Option<()> {
    if cx.state.cpu_features[0] & FEATURE_NOAT != 0 {
        cx.error(a.span, "macro requires $at after .set noat");
        return None;
    }
    abi::mark(cx.state, reg::AT);
    Some(())
}

impl Mips {
    pub(super) fn load_address(&self, cx: &mut AsmCtx<'_>, a: &Args<'_>) -> Option<Vec<Variant>> {
        a.arity(cx, 2)?;
        let dest = a.gpr(cx, 0)?;
        let new_abi = self.abi != super::Abi::O32;
        let wide = self.abi == super::Abi::N64 && super::isa::wide_addresses(cx.state);
        if a.mnemonic == "dla" && !super::isa::Isa::active(cx.state).wide() {
            cx.error(a.span, "`dla` needs a 64-bit MIPS target");
            return None;
        }
        let addiu = if wide { DADDIU } else { ADDIU };
        let addu = if wide { DADDU } else { ADDU };
        let (base, v) = if let Some(mem) = a.ops[1].mem() {
            abi::mark(cx.state, mem.base);
            (
                mem.base,
                mem.disp.unwrap_or_else(|| Imm {
                    expr: cx.exprs.int(0, a.span),
                    span: a.span,
                    mods: RelocMods::default(),
                }),
            )
        } else {
            (reg::ZERO, a.imm(cx, 1)?)
        };
        if !v.mods.is_empty() {
            cx.error(
                v.span,
                "an address macro selects its own relocation operators",
            );
            return None;
        }
        let mut w = Words::new(self.endian);
        if let Some(n) = cx.constant(v.expr)
            && signed16(n)
            && base != reg::ZERO
        {
            w.push(addiu | rt(dest.num) | rs(base.num) | imm(n));
            return Some(vec![w.finish()]);
        }
        let temp = if base != reg::ZERO && dest == base {
            if dest == reg::AT {
                cx.error(v.span, "this address would overwrite its $at base");
                return None;
            }
            scratch(cx, a)?;
            reg::AT
        } else {
            dest
        };
        let add_base = rd(dest.num) | rs(temp.num) | rt(base.num) | addu;
        if cx.constant(v.expr).is_some() || cx.state.features & super::FEATURE_PIC == 0 {
            if cx.constant(v.expr).is_some() {
                if wide {
                    pseudo::load_doubleword(cx, &mut w, temp, v, addiu)?;
                } else {
                    pseudo::load_constant(cx, &mut w, temp, v, addiu)?;
                }
            } else {
                pseudo::absolute_address(cx, &mut w, temp, base, v, wide)?;
            }
            if base != reg::ZERO {
                w.push(add_base);
            }
            return Some(vec![w.finish()]);
        }

        let (symbol, addend) = symbol_addend(cx, v)?;
        if !(-0x8000_0000..=0x7fff_ffff).contains(&addend) {
            cx.error(
                v.span,
                "a PIC address addend must fit in a signed 32-bit word",
            );
            return None;
        }
        let gp = gp::current(cx.state);
        abi::mark(cx.state, gp);
        let load = (if wide { LD } else { LW }) | rt(temp.num) | rs(gp.num);
        let large = !signed16(addend);
        if large {
            if dest == reg::AT || base == reg::AT {
                cx.error(
                    v.span,
                    "a large PIC offset needs $at as a separate scratch register",
                );
                return None;
            }
            scratch(cx, a)?;
        }
        let mut expand = |local: bool| -> Option<Variant> {
            let mut w = Words::new(self.endian);
            let call = !local && dest.num == 25 && base == reg::ZERO && addend == 0;
            let relocation = if call {
                reloc::CALL16
            } else if new_abi {
                reloc::GOT_DISP
            } else {
                reloc::GOT16
            };
            let expr = if !local {
                symbol
            } else if !new_abi && large {
                // The high part is added separately. Bias the GOT page by
                // the sign-extended low part that the LO16 will complete.
                let low = cx.exprs.int(addend as i16 as u64, v.span);
                cx.exprs
                    .alloc(ExprKind::Binary(BinOp::Add, symbol, low), v.span)
            } else {
                v.expr
            };
            w.push_fixup(load, expr, got_fixup(relocation, false, true), v.span);

            let needs_add = if local { !new_abi } else { addend != 0 };
            let early = large && needs_add && temp == reg::AT;
            if early {
                w.push(add_base);
            }
            if large && needs_add {
                if local {
                    w.push(LUI | rt(1) | imm((addend + 0x8000) >> 16));
                    w.push_fixup(
                        ADDIU | rt(1) | rs(1),
                        expr,
                        FixupKind::data(4)
                            .with_reloc(reloc::LO16)
                            .scatter(field_imm16),
                        v.span,
                    );
                } else {
                    let offset = Imm {
                        expr: cx.exprs.int(addend as u64, v.span),
                        ..v
                    };
                    pseudo::load_constant(cx, &mut w, reg::AT, offset, addiu)?;
                }
                w.push(addu | rd(dest.num) | rs(dest.num) | rt(1));
            } else if needs_add {
                let word = addiu | rt(temp.num) | rs(temp.num);
                if local {
                    w.push_fixup(
                        word,
                        expr,
                        FixupKind::data(4)
                            .with_reloc(reloc::LO16)
                            .scatter(field_imm16),
                        v.span,
                    );
                } else {
                    w.push(word | imm(addend));
                }
            }
            if !early && base != reg::ZERO {
                w.push(add_base);
            }
            Some(w.finish())
        };
        Some(alternatives(expand(true)?, expand(false)?))
    }

    /// A PIC jump is an unconditional branch. GNU as treats a literal as
    /// a displacement here. A cross-section o32 branch names its label
    /// directly so a large section offset never has to fit in the field.
    pub(super) fn pic_jump(&self, cx: &mut AsmCtx<'_>, a: &Args<'_>) -> Option<Vec<Variant>> {
        a.arity(cx, 1)?;
        let v = a.target(cx, 0)?;
        let mut w = Words::new(self.endian);
        abi::mark_zero(cx.state);
        let branch = 0x1000_0000;
        if let Some(n) = cx.constant(v.expr) {
            if !(-0x20000..0x20000).contains(&n) || (n & 3) != 0 {
                cx.error(
                    v.span,
                    "a PIC jump needs a word-aligned, signed 18-bit displacement",
                );
                return None;
            }
            w.push(branch | imm(n >> 2));
        } else {
            let mut kind = super::encode::branch_fixup();
            if self.abi == super::Abi::O32 {
                kind = kind.with_reloc_symbol(RelocSymbol::Symbol);
            }
            w.push_fixup(branch, v.expr, kind, v.span);
        }
        Some(vec![w.finish()])
    }

    /// A symbolic `jal` loads $t9 then calls it. The R_MIPS_JALR hint
    /// lets the linker replace the indirect call with a branch.
    pub(super) fn pic_call(&self, cx: &mut AsmCtx<'_>, a: &Args<'_>) -> Option<Vec<Variant>> {
        a.arity(cx, 1)?;
        let v = a.target(cx, 0)?;
        let (_, addend) = symbol_addend(cx, v)?;
        let gp = gp::current(cx.state);
        abi::mark(cx.state, gp);
        abi::mark(cx.state, Reg::gpr(25));
        abi::mark(cx.state, reg::RA);
        let new_abi = self.abi != super::Abi::O32;
        let wide = self.abi == super::Abi::N64 && super::isa::wide_addresses(cx.state);
        let mut expand = |local: bool| {
            let mut w = Words::new(self.endian);
            let relocation = if !local {
                reloc::CALL16
            } else if new_abi {
                reloc::GOT_DISP
            } else {
                reloc::GOT16
            };
            let load = (if wide { LD } else { LW }) | rt(25) | rs(gp.num);
            let mut kind = got_fixup(relocation, false, true);
            if !local && !new_abi {
                kind = kind.with_addend_limits(-0x8000, 0x7fff);
            }
            w.push_fixup(load, v.expr, kind, v.span);
            if local && !new_abi {
                w.push_fixup(
                    ADDIU | rt(25) | rs(25),
                    v.expr,
                    FixupKind::data(4)
                        .with_reloc(reloc::LO16)
                        .scatter(field_imm16),
                    v.span,
                );
            }
            let jalr = JALR | rd(31) | rs(25);
            if new_abi || addend == 0 {
                let mut hint = FixupKind::data(4)
                    .with_reloc(reloc::JALR)
                    .linker_only()
                    .scatter(|word, _| word);
                if !new_abi {
                    hint = hint.with_reloc_symbol(RelocSymbol::Symbol);
                }
                w.push_fixup(jalr, v.expr, hint, v.span);
            } else {
                w.push(jalr);
            }
            self.restore_gp(cx, &mut w);
            w.finish()
        };
        Some(alternatives(expand(true), expand(false)))
    }

    pub(super) fn jump_register(&self, cx: &mut AsmCtx<'_>, a: &Args<'_>) -> Option<Vec<Variant>> {
        let mut w = Words::new(self.endian);
        if a.mnemonic == "j" {
            a.arity(cx, 1)?;
            let jr = if super::isa::Isa::active(cx.state).rev == 6 {
                JALR
            } else {
                JR
            };
            w.push(jr | rs(a.gpr(cx, 0)?.num));
        } else {
            a.arity_between(cx, 1, 2)?;
            let dest = if a.ops.len() == 1 {
                abi::mark(cx.state, reg::RA);
                reg::RA
            } else {
                a.gpr(cx, 0)?
            };
            let src = a.gpr(cx, a.ops.len() - 1)?;
            w.push(JALR | rd(dest.num) | rs(src.num));
            self.restore_gp(cx, &mut w);
        }
        Some(vec![w.finish()])
    }
}
