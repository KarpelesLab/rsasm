//! Address selectors and split relocations shared by VOBJ and o65.

use super::Format;
use crate::arch::Endian;
use crate::assembler::{Assembler, Relocation};
use crate::expr::{ExprKind, ExprRef, UnOp};
use crate::reloc::RelocDesc;
use crate::section::{FieldEncoding, FixupKind, SectionId};
use crate::symbol::Binding;

// A record carries a mask of the source address bits that the linker
// places in the low bits of the specified byte or word. Zero internally
// denotes an unmasked relocation, written as -1 in VOBJ and by width in o65.
pub(crate) fn relocate(
    asm: &mut Assembler,
    section: SectionId,
    fi: usize,
    offset: u64,
    e: ExprRef,
    k: &FixupKind,
    out: &mut Vec<Relocation>,
) {
    let span = asm.exprs.span(e);
    let arch = asm.frag_arch(section.0 as usize, fi).0;
    let (name, unit) = match asm.options.format {
        Format::O65 => (
            "o65",
            (arch.name() == asm.target().name() && super::o65::supports(arch)).then_some(1),
        ),
        _ => ("VOBJ", super::vobj::common_unit(arch, asm.target())),
    };
    let Some(unit) = unit else {
        asm.diags.error(
            span,
            format!("this reference needs a different {name} target"),
        );
        return;
    };
    let endian = arch.endian();
    if k.size == 0
        || k.size > 4
        || !k.size.is_multiple_of(unit)
        || !offset.is_multiple_of(unit.into())
        || k.always_reloc
        || k.pc_align > 1
        || asm.find_modifier(e).is_some()
    {
        asm.diags
            .error(span, format!("this field has no {name} relocation"));
        return;
    }
    let (inner, mask) = match asm.exprs.get(e).kind {
        ExprKind::Unary(op, inner) if k.size == 1 && !k.pcrel => match op {
            UnOp::Low => (inner, 0xff),
            UnOp::High => (inner, 0xff00),
            UnOp::Bank => (inner, 0xff0000),
            _ => (e, 0),
        },
        ExprKind::Unary(UnOp::LowW, inner) if k.size == 2 && !k.pcrel => (inner, 0xffff),
        _ => (e, 0),
    };
    let v = match asm.eval(inner) {
        Ok(v) => v,
        Err(err) => {
            asm.diags.emit(err.into_diagnostic());
            return;
        }
    };
    let (Some(symbol), None) = (v.plus, v.minus) else {
        asm.diags.error(
            span,
            format!("{name} requires a symbol plus a constant for this relocation"),
        );
        return;
    };
    let mut addend = v.addend;
    if k.pcrel {
        addend = addend.wrapping_sub(i64::from(k.adjust));
    }
    // Refer to a section for local labels, including anonymous labels.
    // Refer to imports and exported definitions by name.
    let symbol = if asm.symbols.get(symbol).binding == Binding::Local
        && let Some((sec, at)) = asm.symbol_target_section(symbol)
    {
        if !at.is_multiple_of(unit.into()) {
            asm.diags
                .error(span, "the target label is between addressable words");
            return;
        }
        addend = addend.wrapping_add((at / u64::from(unit)) as i64);
        asm.section_symbol(sec)
    } else {
        asm.symbols.get_mut(symbol).used = true;
        symbol
    };
    let mut emit = |relative: u8, size: u8, kind| {
        let mut desc = RelocDesc::of(k);
        desc.size = size;
        out.push(Relocation {
            section,
            offset: offset + u64::from(relative),
            symbol: Some(symbol),
            addend,
            kind,
            desc,
        });
    };
    match k.encoding {
        FieldEncoding::Whole if k.accepts.is_none() => emit(0, k.size, mask),
        FieldEncoding::Parts(parts) if !k.pcrel && mask == 0 => {
            for part in parts.iter().filter(|p| p.width != 0) {
                let size = part.width.div_ceil(8 * unit) * unit;
                let byte = part.destination / 8;
                if !part.destination.is_multiple_of(8 * unit) || byte + size > k.size {
                    asm.diags
                        .error(span, format!("{name} cannot place this split field"));
                    return;
                }
                let at = if endian == Endian::Big {
                    k.size - size - byte
                } else {
                    byte
                };
                emit(at, size, (part.mask() << part.source) as u32);
            }
        }
        _ => asm.diags.error(
            span,
            format!("cannot represent this instruction field in {name}"),
        ),
    }
}
