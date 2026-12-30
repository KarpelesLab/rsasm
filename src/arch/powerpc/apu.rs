//! NXP VLEPIM section 2.1. GNU as records embedded auxiliary processor
//! units (APUs) once each, in the order their instructions occur.
use crate::arch::{ArchState, AttrBody, AttrSection};

#[derive(Copy, Clone)]
pub(super) enum Apu {
    Isel,
    Pmr,
    MachineCheck,
    CacheLock,
    Spe,
    Efs,
    BranchLock,
    Vle,
}

/// APU identifiers in enum order. Each advertised revision is 1.
const IDS: [u16; 8] = [0x40, 0x41, 0x42, 0x43, 0x100, 0x101, 0x102, 0x104];

impl Apu {
    // The low byte holds a membership bitmap. Above that, a nibble per
    // APU stores its place in the note. ArchState::used survives .arch.
    pub(super) fn used(self, state: &ArchState) -> bool {
        state.used & (1 << self as u8) != 0
    }

    pub(super) fn record(self, state: &mut ArchState) {
        if !self.used(state) {
            let position = (state.used as u8).count_ones();
            state.used |= (1 << self as u8) | (u64::from(position) << (8 + 4 * self as u8));
        }
    }
}

pub(super) fn attributes(state: &ArchState) -> Vec<AttrSection> {
    let size = (state.used as u8).count_ones() * 4;
    if size == 0 {
        return Vec::new();
    }
    let mut note = Vec::with_capacity(20 + size as usize);
    note.extend_from_slice(&8_u32.to_be_bytes());
    note.extend_from_slice(&size.to_be_bytes());
    note.extend_from_slice(&2_u32.to_be_bytes());
    note.extend_from_slice(b"APUinfo\0");
    note.resize(20 + size as usize, 0);
    for (i, id) in IDS.iter().enumerate() {
        if state.used & (1 << i) != 0 {
            let position = (state.used >> (8 + i * 4)) & 0xf;
            let at = 20 + position as usize * 4;
            note[at..at + 2].copy_from_slice(&id.to_be_bytes());
            note[at + 3] = 1;
        }
    }
    vec![AttrSection {
        name: ".PPC.EMB.apuinfo",
        sh_type: 7, // SHT_NOTE
        sh_flags: 0,
        align: 1,
        entsize: 0,
        body: AttrBody::Bytes(note),
    }]
}
