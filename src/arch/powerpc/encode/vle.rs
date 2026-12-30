//! Power ISA VLE fields, from NXP VLEPEM Rev. 1 and the ELF supplement
//! in VLEPIM. Short instructions use a 16-bit word. Long instructions and
//! the Book E instructions available in this mode occupy two halfwords.

use super::*;
use crate::arch::powerpc::insn::VleField::{self, *};

impl Encoder<'_, '_> {
    pub(super) fn vle(&mut self, field: VleField, op: &Operand) {
        match field {
            Rx | Ry | Arx | Ary => {
                let r = self.vle_gpr(op, matches!(field, Arx | Ary));
                self.put(if matches!(field, Rx | Arx) { 0 } else { 4 }, r);
            }
            Offset5 => match self.constant(op, "immediate") {
                Some(v @ 1..=32) => self.word |= ((v - 1) as u64) << 4,
                Some(_) => self.reject(op, "immediate must be 1 to 32"),
                None => {}
            },
            Crd | Crs => match self.crf(op) {
                Some(v @ 0..=3) => self.put(if field == Crd { RT } else { CRFS }, Some(v)),
                Some(_) => self.reject(op, "this VLE form needs cr0 through cr3"),
                None => {}
            },
            Mem8 => self.vle_memory(op, None),
            MemScaled(unit) => self.vle_memory(op, Some(unit)),
            Sci8 | NegSci8 => {
                let Some(v) = self.constant(op, "scaled immediate") else {
                    return;
                };
                if !(i64::from(i32::MIN)..=i64::from(u32::MAX)).contains(&v) {
                    return self.reject(op, "scaled immediate must fit in 32 bits");
                }
                let bits = if field == NegSci8 {
                    (v as u32).wrapping_neg()
                } else {
                    v as u32
                };
                match scaled_byte(bits) {
                    Some(bits) => self.word |= u64::from(bits),
                    None => self.reject(
                        op,
                        "VLE scaled immediate needs one byte with all other bits zero or all one",
                    ),
                }
            }
            Li20 | UimmA | UimmD | SimmD | NegSimmD => self.vle_split(op, field),
            Rel8 => self.vle_branch(op, 2, 9, reloc::VLE_REL8, rel8),
            Rel15 => self.vle_branch(op, 4, 16, reloc::VLE_REL15, rel15),
            Rel24Vle => self.vle_branch(op, 4, 25, reloc::VLE_REL24, rel24),
        }
    }

    fn vle_gpr(&mut self, op: &Operand, alternate: bool) -> Option<u32> {
        match (alternate, self.gpr(op)?) {
            (false, r @ (0..=7 | 24..=31)) => Some(r & 15),
            (true, r @ 8..=23) => Some(r - 8),
            (false, _) => {
                self.reject(op, "short VLE register must be r0 to r7 or r24 to r31");
                None
            }
            (true, _) => {
                self.reject(op, "alternate VLE register must be r8 to r23");
                None
            }
        }
    }

    fn vle_memory(&mut self, op: &Operand, scale: Option<u8>) {
        let OperandKind::Mem(Mem {
            disp,
            base,
            base_span,
        }) = op.kind
        else {
            return self.expected(op, "a memory operand of the form `d(rA)`");
        };
        let reg = Operand {
            kind: OperandKind::Value(base),
            span: base_span,
        };
        let d = match disp {
            None => 0,
            Some(e) => {
                let Some(v) = self.cx.constant(e).filter(|_| self.modifier(e).is_none()) else {
                    return self.reject(op, "a constant displacement is required");
                };
                v
            }
        };
        if let Some(step) = scale {
            let unit = i64::from(step);
            if d % unit != 0 || !(0..=15 * unit).contains(&d) {
                return self.reject(
                    op,
                    format!(
                        "short VLE displacement must be a multiple of {unit} in 0..={}",
                        15 * unit
                    ),
                );
            }
            let rx = self.vle_gpr(&reg, false);
            self.put(0, rx);
            self.word |= ((d / unit) as u64) << 8;
            return;
        }
        if !(-128..=127).contains(&d) {
            return self.reject(op, "VLE displacement must be -128 to 127");
        }
        let Some(ra) = self.gpr(&reg) else { return };
        let rt = ((self.word >> RT) & 31) as u32;
        // VLEPEM specifies these forms as invalid even on processors
        // whose assembler accepts the overlapping registers.
        match self.mnemonic {
            "e_lbzu" | "e_lhau" | "e_lhzu" | "e_lwzu" if ra == rt => {
                return self.reject(&reg, "update load would overwrite its base register");
            }
            "e_lbzu" | "e_lhau" | "e_lhzu" | "e_lwzu" | "e_stbu" | "e_sthu" | "e_stwu"
                if ra == 0 =>
            {
                return self.reject(&reg, "an update instruction cannot use r0 as its base");
            }
            "e_lmw" if ra >= rt => {
                return self.reject(&reg, "multiple load would overwrite its base register");
            }
            _ => {}
        }
        self.put(RA, Some(ra));
        self.word |= d as u64 & 0xff;
    }

    fn vle_branch(
        &mut self,
        op: &Operand,
        size: u8,
        bits: u8,
        reloc: u32,
        write: fn(u64, i64) -> u64,
    ) {
        let Some(Value::Expr(e)) = Self::plain(op) else {
            return self.expected(op, "a branch target");
        };
        if self.modifier(e).is_some() {
            return self.reject(op, "VLE branches take no relocation modifier");
        }
        let kind = FixupKind::pcrel(size, 0)
            .with_reloc(reloc)
            .with_field(bits, 2)
            .scatter(write);
        // GNU as reads a number as a byte displacement and a symbol as
        // a target. In either case the base is the instruction address.
        if let Some(d) = self.cx.constant(e) {
            if !kind.fits(d.into()) {
                return self.reject(
                    op,
                    "VLE branch displacement is out of range or not a multiple of 2",
                );
            }
            self.word = write(self.word, d);
        } else {
            self.fixups.push(Fixup {
                offset: 0,
                expr: e,
                span: op.span,
                kind,
            });
        }
    }

    fn vle_split(&mut self, op: &Operand, field: VleField) {
        let Some(Value::Expr(e)) = Self::plain(op) else {
            return self.expected(op, "an immediate");
        };
        let (min, max, write): (i64, i64, fn(u64, i64) -> u64) = match field {
            Li20 => (-524288, 524287, split20),
            UimmA => (0, 65535, split16a),
            UimmD => (0, 65535, split16d),
            SimmD => (-32768, 65535, split16d),
            NegSimmD => (-65535, 32768, split16d),
            _ => unreachable!(),
        };
        let v = match self.halfword_value(op, e) {
            Folded::Invalid => return,
            Folded::Symbolic => return self.vle_split_fixup(op, e, field),
            // The unmodified e_li operand is signed 20 bits. The assembler
            // and linker sign-extend a selected halfword into that field.
            Folded::Truncated(v) if field == Li20 => i64::from(v as i16),
            Folded::Truncated(v) => v,
            Folded::Plain(v) if (min..=max).contains(&v) => v,
            Folded::Plain(_) => {
                return self.reject(op, format!("VLE immediate must be {min} to {max}"));
            }
        };
        self.word = write(self.word, if field == NegSimmD { -v } else { v });
    }

    fn vle_split_fixup(&mut self, op: &Operand, e: ExprRef, field: VleField) {
        use reloc::*;
        // The split relocations can select halves of S+A, but none of
        // them can negate the value for a subtract alias.
        if field == NegSimmD {
            return self.reject(op, "a negated VLE split immediate must be a constant");
        }
        let a = matches!(field, Li20 | UimmA);
        let Some(name) = self.modifier(e) else {
            return self.reject(op, "a VLE split immediate needs an @l, @h or @ha modifier");
        };
        let (ra, rd) = match name.as_str() {
            "l" => (VLE_LO16A, VLE_LO16D),
            "h" => (VLE_HI16A, VLE_HI16D),
            "ha" => (VLE_HA16A, VLE_HA16D),
            "sdarel@l" => (VLE_SDAREL_LO16A, VLE_SDAREL_LO16D),
            "sdarel@h" => (VLE_SDAREL_HI16A, VLE_SDAREL_HI16D),
            "sdarel@ha" => (VLE_SDAREL_HA16A, VLE_SDAREL_HA16D),
            _ => return self.reject(op, format!("unsupported VLE split relocation `@{name}`")),
        };
        let mut kind = FixupKind::data(4)
            .with_reloc(if a { ra } else { rd })
            .scatter(match field {
                Li20 => |word, v| split20(word, i64::from(v as i16)),
                UimmA => split16a,
                _ => split16d,
            });
        if name.starts_with("sdarel@") {
            kind = kind.link(LinkValue::LinkerOnly(SDA)).linker_only();
        } else if let Some(Half {
            link: Linked::Part(fold),
            ..
        }) = halfword_modifier(Some(&name))
        {
            kind = kind.link(LinkValue::Split(fold));
        }
        self.fixups.push(Fixup {
            offset: 0,
            expr: e,
            span: op.span,
            kind,
        });
    }
}

/// SCI8 selects a single byte in a 32-bit word. F fills the other three
/// bytes with 0x00 or 0xff. Pick the low byte for both uniform patterns.
fn scaled_byte(bits: u32) -> Option<u32> {
    for index in 0..4 {
        let shift = 8 * index;
        let outside = !(0xff << shift);
        let fill = match bits & outside {
            0 => 0,
            n if n == outside => 1 << 10,
            _ => continue,
        };
        return Some(fill | index << 8 | ((bits >> shift) & 0xff));
    }
    None
}

fn split16a(word: u64, v: i64) -> u64 {
    let n = v as u64;
    word | ((n & 0xf800) << 5) | (n & 0x7ff)
}
fn split16d(word: u64, v: i64) -> u64 {
    let n = v as u64;
    word | ((n & 0xf800) << 10) | (n & 0x7ff)
}
fn split20(word: u64, v: i64) -> u64 {
    split16a(word, v) | ((v as u64 & 0xf0000) >> 5)
}

fn rel8(word: u64, v: i64) -> u64 {
    word | ((v as u64 >> 1) & 0xff)
}
fn rel15(word: u64, v: i64) -> u64 {
    word | (v as u64 & 0xfffe)
}
fn rel24(word: u64, v: i64) -> u64 {
    word | (v as u64 & 0x1ff_fffe)
}
