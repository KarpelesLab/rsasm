//! ELF relocation types for MIPS (`R_MIPS_*`).
//!
//! The numbers come from the MIPS psABI. Only the handful this backend can
//! actually produce are listed.
//!
//! # Composite types
//!
//! n64 is the one ABI whose `r_info` holds three relocation types rather
//! than one, applied innermost first, and the nested operators are what it
//! exists for: `%hi(%neg(%gp_rel(x)))` is `GPREL16` negated by `SUB` and
//! then narrowed to a high half by `HI16`. [`compose`] packs such a chain
//! into the single number a fixup carries, one type per byte, and the ELF
//! writer unpacks it into the `r_type`, `r_type2` and `r_type3` of an n64
//! entry. n32 uses successive ELF32 RELA records for the same field.
//! o32 only accepts a single type.

use crate::assembler::{Assembler, Relocation};
use crate::section::{FragKind, SectionId};
use crate::symbol::{Binding, SymbolId};
use std::collections::{BTreeMap, HashMap};

pub const R16: u32 = 1;
pub const R32: u32 = 2;
/// The 26-bit field of `j` / `jal`, holding a word index into the current
/// 256 MB region rather than a displacement.
pub const R26: u32 = 4;
/// High half of a 32-bit address, biased so that a sign-extended `LO16`
/// added to it lands on the right value.
pub const HI16: u32 = 5;
pub const LO16: u32 = 6;
/// The offset of `x` from `$gp`, which only the linker knows.
pub const GPREL16: u32 = 7;
/// The offset from `$gp` of the GOT entry holding `x`. Against a local
/// symbol it names the entry for the symbol's *page*, which a `%lo`
/// completes; against a global one, the entry for the symbol itself.
pub const GOT16: u32 = 9;
/// The 16-bit word displacement of a conditional branch.
pub const PC16: u32 = 10;
/// The same as [`GOT16`], for an entry a call goes through, which the
/// linker may point at a stub.
pub const CALL16: u32 = 11;
/// A 32-bit offset from `$gp`, which `.gpword` writes.
pub const GPREL32: u32 = 12;
pub const R64: u32 = 18;
/// The offset of the GOT entry holding `x`, in an ABI whose GOT entry is a
/// whole address rather than a page: n32 and n64's `%got_disp`.
pub const GOT_DISP: u32 = 19;
/// The entry for the page `x` is in, and `x`'s offset within that page, for
/// a local symbol under the new ABIs.
pub const GOT_PAGE: u32 = 20;
pub const GOT_OFST: u32 = 21;
/// The halves of a GOT offset too large for one field, which `%got_hi` and
/// `%got_lo` split an address of the GOT itself into.
pub const GOT_HI16: u32 = 22;
pub const GOT_LO16: u32 = 23;
/// Negation, which only ever composes another type: GNU as stops with an
/// internal error on a `%neg` that wraps nothing else.
pub const SUB: u32 = 24;
pub const HIGHER: u32 = 28;
pub const HIGHEST: u32 = 29;
/// The halves of a call's GOT offset, as [`GOT_HI16`] and [`GOT_LO16`] are
/// of an ordinary one.
pub const CALL_HI16: u32 = 30;
pub const CALL_LO16: u32 = 31;
/// A linker hint on an indirect call whose target is known.
pub const JALR: u32 = 37;
pub const PC32: u32 = 248;

/// The thread-local access models, which are the same numbers in all three
/// ABIs: n64 packs three relocation types into one `r_info`, but every
/// thread-local operator fills only the first and leaves the other two
/// `R_MIPS_NONE`, as both references do.
///
/// `TLS_GD` and `TLS_LDM` name the two-word GOT entry `__tls_get_addr` is
/// given, for general dynamic and for local dynamic; `TLS_GOTTPREL` the
/// one-word entry initial exec reads. The `DTPREL` halves are a variable's
/// offset within its module's block, which local dynamic adds to what the
/// call returned, and the `TPREL` halves its offset from the thread pointer,
/// which only local exec knows without asking.
pub const TLS_GD: u32 = 42;
pub const TLS_LDM: u32 = 43;
pub const TLS_DTPREL_HI16: u32 = 44;
pub const TLS_DTPREL_LO16: u32 = 45;
pub const TLS_GOTTPREL: u32 = 46;
pub const TLS_TPREL_HI16: u32 = 49;
pub const TLS_TPREL_LO16: u32 = 50;

/// Whole TLS offsets in data, relative to the module's block or the
/// thread pointer. llvm-mc supports all four, including `.tpreldword`.
pub const TLS_DTPREL32: u32 = 39;
pub const TLS_DTPREL64: u32 = 41;
pub const TLS_TPREL32: u32 = 47;
pub const TLS_TPREL64: u32 = 48;

/// Pair o32 split addends, then insert compiler-emitted `JALR` hints and
/// other explicit `.reloc` entries as GNU as does. n32 and n64 have
/// complete RELA addends, so they only need the second step.
pub(crate) fn order(asm: &mut Assembler, first_explicit: usize) {
    let mut relocs = std::mem::take(&mut asm.relocs);
    if !crate::output::elf::target_uses_rela(asm.target()) {
        for section in relocs[..first_explicit].chunk_by_mut(|a, b| a.section == b.section) {
            pair(asm, section);
        }
    }
    if first_explicit == relocs.len() {
        asm.relocs = relocs;
        return;
    }
    // Keep source order among explicit entries. A stable merge lets an
    // instruction's own relocation precede a hint at the same offset.
    let mut explicit = relocs.split_off(first_explicit);
    explicit.sort_by_key(|r| r.section);
    let mut explicit = explicit.into_iter().peekable();
    asm.relocs.reserve(relocs.len() + explicit.len());
    for r in relocs {
        while let Some(hint) = explicit.next_if(|e| (e.section, e.offset) < (r.section, r.offset)) {
            asm.relocs.push(hint);
        }
        asm.relocs.push(r);
    }
    asm.relocs.extend(explicit);
}

// Low relocation type, original symbol, complete addend. Local labels
// in one section may have folded to the same section symbol by now.
type Key = (u32, SymbolId, i64);

struct High {
    key: Key,
    index: usize,
    position: usize,
    frag: usize,
    fixup: usize,
}

struct Lows {
    first: usize,
    free: BTreeMap<usize, usize>,
}

/// In o32 a linker reads a high relocation's low bits from a following
/// LO16. Interleaving two addresses can change a carry by 0x10000 when
/// their low halves differ. Place each high part immediately before its
/// low part, without changing the instructions' order.
fn pair(asm: &mut Assembler, relocs: &mut [Relocation]) {
    if !relocs
        .iter()
        .any(|r| matches!(r.kind, HI16 | GOT16 | TLS_DTPREL_HI16 | TLS_TPREL_HI16))
    {
        return;
    }
    let mut highs: Vec<High> = Vec::new();
    let mut lows: BTreeMap<Key, Lows> = BTreeMap::new();
    for (position, (offset, symbol, frag, fixup)) in sites(asm, relocs[0].section).enumerate() {
        let Ok(i) = relocs.binary_search_by_key(&offset, |r| r.offset) else {
            continue;
        };
        let r = &relocs[i];
        let low = match r.kind {
            HI16 | LO16 => LO16,
            GOT16
                if r.symbol.is_some_and(|id| {
                    let sym = asm.symbols.get(id);
                    sym.binding == Binding::Local && sym.is_defined()
                }) =>
            {
                LO16
            }
            TLS_DTPREL_HI16 | TLS_DTPREL_LO16 => TLS_DTPREL_LO16,
            TLS_TPREL_HI16 | TLS_TPREL_LO16 => TLS_TPREL_LO16,
            _ => continue,
        };
        let key = (low, symbol, r.addend);
        if low != r.kind {
            highs.push(High {
                key,
                index: i,
                position,
                frag,
                fixup,
            });
        } else {
            let candidates = lows.entry(key).or_insert_with(|| Lows {
                first: i,
                free: BTreeMap::new(),
            });
            if highs
                .last()
                .is_some_and(|h| h.position + 1 == position && h.key == key)
            {
                highs.pop();
            } else {
                candidates.free.insert(position, i);
            }
        }
    }
    // GNU as prefers the smallest matching addend at or above the high
    // part's, e.g. %hi(x) with %lo(x+2). Match later pairs first and
    // share a low part only when no unpaired candidate remains.
    let mut moves = HashMap::new();
    let mut moved = None;
    for h in highs.into_iter().rev() {
        let (ty, symbol, _) = h.key;
        let Some((key, candidates)) = lows.range_mut(h.key..=(ty, symbol, i64::MAX)).next() else {
            continue;
        };
        // Moving a run of high parts out of the way can expose an
        // adjacent exact match. Preserve it before considering later lows.
        let next = match moved {
            Some((i, next)) if i == h.position + 1 => next,
            _ => h.position + 1,
        };
        if *key == h.key && candidates.free.remove(&next).is_some() {
            continue;
        }
        let lo = candidates
            .free
            .pop_last()
            .map_or(candidates.first, |(_, i)| i);
        let (offset, addend) = (relocs[lo].offset, relocs[lo].addend);
        let r = &mut relocs[h.index];
        if r.addend != addend {
            // The matched low part can introduce a carry. Re-encode the
            // high field from the same full addend the linker will see.
            r.addend = addend;
            let arch = asm.target();
            let endian = arch.endian();
            let value = arch.rel_field(r.kind, addend, 0, true);
            let frag = &mut asm.section_mut(r.section).frags[h.frag];
            if let FragKind::Bytes { variants, chosen } = &mut frag.kind {
                let v = &mut variants[*chosen];
                let field = v.fixups[h.fixup];
                let at = field.offset as usize;
                field.kind.write(
                    endian,
                    &mut v.bytes[at..at + field.kind.size as usize],
                    value,
                );
            }
        }
        if h.index + 1 != lo {
            moves.insert((r.offset, r.kind), offset);
            moved = Some((h.position, next));
        }
    }
    if !moves.is_empty() {
        relocs.sort_by_key(|r| {
            moves
                .get(&(r.offset, r.kind))
                .map_or((r.offset, true), |&off| (off, false))
        });
    }
}

/// Pairing uses the original symbolic fixups. A local branch between two
/// instructions still separates them even if its distance is now known.
fn sites(
    asm: &Assembler,
    section: SectionId,
) -> impl Iterator<Item = (u64, SymbolId, usize, usize)> {
    asm.section(section)
        .frags
        .iter()
        .enumerate()
        .flat_map(move |(fi, frag)| {
            let fields = match &frag.kind {
                FragKind::Bytes { variants, chosen } => &variants[*chosen].fixups[..],
                _ => &[],
            };
            fields.iter().enumerate().filter_map(move |(i, field)| {
                let symbol = asm.eval_ref(field.expr).ok()?.plus?;
                Some((frag.offset + u64::from(field.offset), symbol, fi, i))
            })
        })
}

/// Packs a chain of relocation types, innermost first, into the one number
/// a fixup carries. Both n32 and n64 can represent all three.
pub fn compose(types: &[u32]) -> u32 {
    let mut packed = 0;
    for (i, t) in types.iter().enumerate().take(3) {
        packed |= t << (8 * i);
    }
    packed
}

/// The absolute relocation for an `n`-byte data reference.
pub fn abs(n: u8) -> Option<u32> {
    Some(match n {
        2 => R16,
        4 => R32,
        8 => R64,
        _ => return None,
    })
}

/// The PC-relative relocation for an `n`-byte data reference. MIPS has no
/// PC-relative data relocation narrower than 32 bits.
pub fn pcrel(n: u8) -> Option<u32> {
    match n {
        4 => Some(PC32),
        _ => None,
    }
}
