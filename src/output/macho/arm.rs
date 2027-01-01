//! Apple arm/reloc.h and nlist.h. The linker reconstructs a full address
//! from the instruction and, for MOVW and MOVT, the following PAIR record.
//! Section offsets in the object are even for Thumb definitions. N_ARM_THUMB_DEF
//! tells ld64 when to set the state bit in the final pointer.

use super::{
    Assembler, Entry, Named, OutputError, Places, Relocation, Sec, SymbolId, generic_reloc,
};
use crate::arch::arm::{self, encode, reloc, thumb};
use crate::arch::{Endian, Interwork};
use crate::reloc::RelocClass;
use std::collections::HashSet;

pub(super) const CPU_SUBTYPE_ARM_V7: u32 = 9;
pub(super) const N_ARM_THUMB_DEF: u16 = 8;

const BR24: u8 = 5;
const THUMB_BR22: u8 = 6;
const HALF: u8 = 8;
const HALF_SECTDIFF: u8 = 9;

/// llvm-mc follows assignments (including offsets) when querying a
/// function's instruction set. A raw `.desc` only affects the nlist entry.
fn thumb_function(asm: &Assembler, id: SymbolId, base: SymbolId) -> bool {
    let marked = |id| {
        let sym = asm.symbols.get(id);
        asm.macho.symbol_desc.get(&id).is_some_and(|d| d.thumb_func)
            || arm::thumb_is_func(sym.target_flags, sym.ty)
    };
    marked(id) || (base != id && marked(base))
}

/// A global Thumb definition contributes its state bit to an address,
/// never to a branch displacement or a scattered relocation's r_value.
pub(super) fn thumb_pointer(asm: &Assembler, r: &Relocation) -> bool {
    r.symbol.is_some_and(|id| {
        let sym = asm.symbols.get(id);
        sym.is_defined()
            && sym.binding != crate::symbol::Binding::Local
            && thumb_function(asm, id, super::alias_base(asm, id))
    })
}

/// The CPU backend uses its ELF relocation numbers to distinguish instruction
/// fields. In particular an unrelocatable ADR or LDR must never turn into a
/// VANILLA relocation, which would overwrite the entire instruction.
pub(super) fn reloc_type(r: &Relocation) -> Option<u8> {
    if r.desc.class != RelocClass::Plain {
        return None;
    }
    Some(match (r.kind, r.desc.size, r.desc.pcrel) {
        (reloc::ABS8, 1, false) | (reloc::ABS16, 2, false) | (reloc::ABS32, 4, false) => {
            generic_reloc::VANILLA
        }
        (reloc::CALL | reloc::JUMP24, 4, true) => BR24,
        (reloc::THM_CALL | reloc::THM_JUMP24, 4, true) => THUMB_BR22,
        (
            reloc::MOVW_ABS_NC | reloc::MOVT_ABS | reloc::THM_MOVW_ABS_NC | reloc::THM_MOVT_ABS,
            4,
            false,
        ) => HALF,
        _ => return None,
    })
}

/// Leave ARM calls, Thumb BLX and branches crossing instruction sets to
/// ld64. Even a call within a section may need a change of state or a stub.
pub(crate) fn interwork(asm: &Assembler, id: SymbolId, class: u8) -> Interwork {
    let base = super::alias_base(asm, id);
    let sym = asm.symbols.get(base);
    let thumb = sym.target_flags & arm::LABEL_THUMB != 0 || thumb_function(asm, id, base);
    let defer = match class {
        arm::IW_ARM_BL | arm::IW_ARM_BL_EARLY | arm::IW_ARM_BLX | arm::IW_THUMB_BLX => true,
        arm::IW_ARM_JUMP => thumb,
        arm::IW_THUMB_BL | arm::IW_THUMB_BL_EARLY | arm::IW_THUMB_JUMP | arm::IW_THUMB_JUMP16 => {
            // The anonymous symbol for `.` has no label flags. A
            // displacement relative to the current instruction stays in
            // its state. Numbered source labels do carry label flags.
            let position = sym.local_number.is_none() && asm.interner.get(sym.name).contains('\0');
            !thumb && !position
        }
        _ => false,
    };
    if defer {
        Interwork::Relocate
    } else {
        Interwork::AsWritten
    }
}

/// An ARM call to a halfword-aligned function cannot carry its address in
/// the word offset. Name the function itself. Also give the linker a symbol
/// for branches that would need an island at the current section addresses.
pub(super) fn branch_target(
    asm: &Assembler,
    places: &Places,
    r: &Relocation,
    named: Named,
    visible: &mut HashSet<SymbolId>,
) -> Named {
    let (Named::Section(_), Some(id)) = (named, r.symbol) else {
        return named;
    };
    let (bias, range) = match reloc_type(r) {
        Some(BR24) => (8, 1 << 25),
        Some(THUMB_BR22) => (4, 1 << 24),
        _ => return named,
    };
    let here = places.addr[r.section.0 as usize] as i64 + r.offset as i64;
    let delta = places.symbol(asm, id).wrapping_sub(here + bias);
    let public = !super::is_temporary(asm.interner.get(asm.symbols.get(id).name));
    if (bias == 8 && public && r.addend == 0) || !(-range..range).contains(&delta) {
        visible.insert(id);
        Named::Symbol(id)
    } else {
        named
    }
}

pub(super) fn instruction(
    asm: &Assembler,
    places: &Places,
    sec: &mut Sec,
    r: &Relocation,
    ty: u8,
    (symbolnum, external): (u32, bool),
) -> Result<(), OutputError> {
    let address = r.offset as u32;
    let offset = r.offset as usize;
    let here = sec.addr as i64 + offset as i64;
    let bytes = sec
        .bytes
        .as_mut()
        .and_then(|b| b.get_mut(offset..offset + 4))
        .ok_or_else(|| {
            OutputError::Unsupported("missing bytes for ARM Mach-O instruction".into())
        })?;
    let target = places.symbol(asm, r.symbol.expect("ARM relocation needs a symbol"));
    let mut field = if external {
        r.addend
    } else {
        target.wrapping_add(r.addend)
    };
    let mut entry = Entry {
        address,
        symbolnum,
        external,
        ty,
        value: None,
        length: 2,
        pcrel: r.desc.pcrel,
    };
    if ty == HALF {
        let upper = matches!(r.kind, reloc::MOVT_ABS | reloc::THM_MOVT_ABS);
        let thumb = matches!(r.kind, reloc::THM_MOVW_ABS_NC | reloc::THM_MOVT_ABS);
        entry.length = u8::from(upper) | (u8::from(thumb) << 1);
        let minus = r.desc.subtrahend.map(|id| places.symbol(asm, id));
        if let Some(minus) = minus {
            if address > 0x00ff_ffff {
                return Err(OutputError::Unsupported(
                    "ARM_RELOC_HALF_SECTDIFF needs a 24-bit section offset".into(),
                ));
            }
            entry.ty = HALF_SECTDIFF;
            entry.value = Some(target as u32);
            field = target.wrapping_sub(minus).wrapping_add(r.addend);
        }
        if !(i32::MIN as i64..=u32::MAX as i64).contains(&field) {
            return Err(OutputError::Unsupported(
                "ARM_RELOC_HALF address does not fit in 32 bits".into(),
            ));
        }
        // Leave an address in a PAIR untagged. The low instruction half
        // can carry the state bit, and ld64 strips it to recover the addend.
        if !upper && !external && thumb_pointer(asm, r) {
            field |= 1;
        }
        let (lo, hi) = (field as u32 & 0xffff, field as u32 >> 16);
        let kind = if thumb {
            thumb::mov16_kind(upper)
        } else {
            encode::mov16_kind(upper)
        };
        kind.write(
            Endian::Little,
            bytes,
            i64::from(if upper { hi } else { lo }),
        );
        // Section records are reversed on output. The pair carries the half
        // that the instruction does not contain, even if that half is zero.
        sec.relocs.push(Entry {
            address: if upper { lo } else { hi },
            symbolnum: 0x00ff_ffff,
            ty: generic_reloc::PAIR,
            value: minus.map(|m| m as u32),
            external: false,
            length: entry.length,
            pcrel: false,
        });
    } else {
        if !external && r.addend != 0 && address <= 0x00ff_ffff {
            entry.value = Some(target as u32);
        }
        let (kind, pc) = match ty {
            BR24 if bytes[3] & 0xfe == 0xfa => (encode::blx_kind(), here + 8),
            BR24 => (encode::bl_kind(), here + 8),
            THUMB_BR22 if r.kind == reloc::THM_JUMP24 => (thumb::bw_kind(), here + 4),
            THUMB_BR22 if bytes[3] & 0x10 == 0 => (thumb::blx_kind(), (here + 4) & !3),
            THUMB_BR22 => (thumb::bl_kind(), here + 4),
            _ => unreachable!("ARM instruction relocation"),
        };
        let delta = field.wrapping_sub(pc);
        if !kind.fits(delta as i128) || (kind.pc_align == 4 && delta & 3 != 0) {
            return Err(OutputError::Unsupported(format!(
                "unaligned or out-of-range ARM Mach-O branch displacement {delta}"
            )));
        }
        kind.write(Endian::Little, bytes, delta);
    }
    sec.relocs.push(entry);
    Ok(())
}

/// Every FDE is a separate record. Use the address of the field itself,
/// even if multiple records were emitted in one assembler fragment.
pub(super) fn frame_difference(
    sec: &mut Sec,
    r: &Relocation,
    target: i64,
    here: i64,
) -> Result<(), OutputError> {
    if r.offset > 0x00ff_ffff || !matches!(r.desc.size, 1 | 2 | 4) {
        return Err(OutputError::Unsupported(
            "ARM frame address does not fit in a scattered relocation".into(),
        ));
    }
    for (address, ty, value) in [
        (0, generic_reloc::PAIR, here),
        (r.offset as u32, generic_reloc::SECTDIFF, target),
    ] {
        sec.relocs.push(Entry {
            address,
            symbolnum: 0,
            external: false,
            ty,
            value: Some(value as u32),
            length: r.desc.size.ilog2() as u8,
            pcrel: false,
        });
    }
    Ok(())
}
