//! POWER, classic PowerPC, and embedded processor selection. One profile
//! bit names the CPU throughout assembly. The existing generic PowerPC
//! targets have no bit set and keep accepting their normal vector tables.
use super::classic_table::{BASE, FORMS, MODELS};
use super::insn::{self, Resolved};
use crate::arch::ArchState;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Family names choose the original or baseline member. A 460 uses the
/// 440 Book E dialect (the same one binutils calls 464).
pub(super) fn profile(name: &str) -> Option<u32> {
    let raw = name
        .strip_prefix("powerpc")
        .or_else(|| name.strip_prefix("ppc"))
        .unwrap_or(name);
    let cpu = raw.strip_prefix('-').unwrap_or(raw);
    let key = match cpu {
        "power" => "pwr",
        "power2" | "pwrx" => "pwr2",
        "40x" | "4xx" => "403",
        "460" | "464" => "440",
        "604" | "6xx" => "603",
        "7xx" | "740" | "755" => "750",
        "gekko" | "broadway" => "750cl",
        "7410" | "7455" | "7xxx" | "74xx" => "7400",
        "821" | "850" | "8xx" => "860",
        "book-e" | "booke32" => "booke",
        "e500v1" | "e500v2" | "e500x2" => "e500",
        _ => cpu,
    };
    MODELS.iter().position(|&m| m == key).map(|i| 1 << i)
}

pub(super) fn selected(state: &ArchState) -> Option<&'static str> {
    MODELS
        .get(state.cpu_features[0].trailing_zeros() as usize)
        .copied()
}

/// e500mc and the generic modern targets use the two-bit AT field.
pub(super) fn legacy_prediction(state: &ArchState) -> bool {
    !matches!(selected(state), None | Some("e500mc"))
}

pub(super) fn supports_extra_sprg(state: &ArchState) -> bool {
    matches!(
        selected(state),
        Some("405" | "440" | "booke" | "e500" | "e500mc" | "vle")
    )
}

/// Group the per-CPU forms and the ordinary table's availability once.
/// The generated arrays remain sorted and borrowable without duplicating
/// the definitions or searching each table for every instruction.
#[derive(Default)]
struct Entry {
    base: u32,
    forms: &'static [(u32, insn::Def)],
}

fn index() -> &'static HashMap<&'static str, Entry> {
    static INDEX: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    INDEX.get_or_init(|| {
        let mut map = HashMap::with_capacity(BASE.len() + FORMS.len());
        for &(name, base) in BASE {
            map.insert(name, Entry { base, forms: &[] });
        }
        for forms in FORMS.chunk_by(|a, b| a.1.name == b.1.name) {
            map.entry(forms[0].1.name).or_default().forms = forms;
        }
        map
    })
}

pub(super) fn lookup(state: &ArchState, name: &str, count: usize) -> Option<Resolved> {
    let chosen = state.cpu_features[0] as u32;
    if chosen == 0
        && let Some(base) = insn::lookup(name)
    {
        return Some(base);
    }
    // Make the baseline scalar, cache and system mnemonics available on
    // the generic targets as well. Extensions with overlapping encodings
    // are selected only by an explicit model.
    let mask = if chosen == 0 {
        profile(if state.bits == 64 { "620" } else { "603" })?
    } else {
        chosen
    };
    let entry = index().get(name)?;
    let mut fallback = None;
    for (models, def) in entry.forms {
        if mask & models == 0 {
            continue;
        }
        let r = Resolved {
            def,
            rc: false,
            oe: false,
        };
        if def.ops.len() == count {
            return Some(r);
        }
        fallback = Some(r);
    }
    if fallback.is_some() {
        return fallback;
    }
    if entry.base & mask != 0 {
        insn::lookup(name)
    } else {
        None
    }
}

pub(super) fn known(name: &str) -> bool {
    index().contains_key(name) || insn::lookup(name).is_some()
}
