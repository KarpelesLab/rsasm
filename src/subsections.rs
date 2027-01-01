//! GAS numbers the streams within a section. The object contains just one
//! section, with all of stream 0 before stream 1, and so on. Parse in source
//! order so numeric local labels and macro state keep their usual meaning.
//! Reorder the fragments before relaxation so branches, alignments, and
//! differences of labels see their actual neighbours.

use crate::arch::ArchState;
use crate::assembler::Assembler;
use crate::mapping::{MapEvent, MapEventKind};
use crate::section::{FragKind, Fragment, Section, SectionId};
use crate::source::Span;
use crate::symbol::{SymbolId, SymbolValue};
use std::collections::HashMap;

#[derive(Default)]
struct StreamState {
    start: u32,
    mapping: Option<&'static str>,
    nop: Option<ArchState>,
}

/// Allocated on the first switch to a nonzero subsection.
#[derive(Default)]
pub(crate) struct Subsections {
    /// (first fragment, subsection number) after each switch.
    switches: Vec<(u32, u16)>,
    start: u32,
    saved: HashMap<u16, StreamState>,
}

impl Section {
    pub(crate) fn subsection(&self) -> u16 {
        self.subsections
            .as_ref()
            .and_then(|s| s.switches.last())
            .map_or(0, |&(_, n)| n)
    }

    pub(crate) fn stream_start(&self) -> u32 {
        self.subsections.as_ref().map_or(0, |s| s.start)
    }

    pub(crate) fn same_run(&self, lo: u32, hi: u32) -> bool {
        let Some(sub) = &self.subsections else {
            return true;
        };
        let i = sub.switches.partition_point(|&(at, _)| at <= lo);
        sub.switches.get(i).is_none_or(|&(at, _)| at > hi)
    }

    // A label records the index of the *next* fragment. A zero-size marker
    // gives a trailing label its own index, distinct from a label at the
    // start of the following run, even when neither run contains any bytes.
    fn end_run(&mut self) {
        self.push(Fragment::new(
            FragKind::Fill {
                pattern: Vec::new(),
                size: 0,
            },
            Span::DUMMY,
        ));
    }

    pub(crate) fn select_subsection(&mut self, number: u16) {
        let old = self.subsection();
        if number == old {
            return;
        }
        let state = StreamState {
            start: self.stream_start(),
            mapping: self.map_state.take(),
            nop: self.nop_state.take(),
        };
        let nonempty = state.start != self.next_frag_index();
        self.end_run();
        let next = self.next_frag_index();
        let sub = self.subsections.get_or_insert_with(Default::default);
        sub.switches.push((next, number));
        if nonempty {
            sub.saved.insert(old, state);
        }
        let saved = sub.saved.remove(&number).unwrap_or(StreamState {
            start: next,
            ..StreamState::default()
        });
        self.map_state = saved.mapping;
        self.nop_state = saved.nop;
        sub.start = saved.start;
    }

    // A stream with only data may have no events at all. Once it follows
    // code that data must interrupt the code range (AAELF32, mapping
    // symbols). Likewise the section's tail follows the highest nonempty
    // subsection, regardless of which stream was being parsed at EOF.
    fn join_mappings(&mut self, sub: &mut Subsections, data: &'static str) {
        if sub.start != self.next_frag_index() {
            let number = sub.switches.last().unwrap().1;
            sub.saved.insert(
                number,
                StreamState {
                    start: sub.start,
                    mapping: self.map_state.take(),
                    nop: self.nop_state.take(),
                },
            );
        }
        let mut streams: Vec<_> = sub.saved.drain().collect();
        streams.sort_unstable_by_key(|&(n, _)| n);
        let mut boundaries = HashMap::with_capacity(streams.len());
        self.map_state = None;
        for (_, state) in streams {
            boundaries.insert(state.start, self.map_state);
            self.map_state = state.mapping.or(Some(data));
            self.nop_state = state.nop;
        }
        // Coalesce a transition at a stream boundary only. Keep explicit
        // pool marks and odd padding events within each stream.
        self.map_events.retain(|event| {
            event.kind != MapEventKind::At
                || boundaries.remove(&event.frag) != Some(Some(event.name))
        });
        if self.flags.exec || self.has_instructions {
            for (frag, prev) in boundaries {
                if prev != Some(data) {
                    self.map_events.push(MapEvent {
                        frag,
                        name: data,
                        kind: MapEventKind::At,
                    });
                }
            }
        }
    }

    /// Return a translation from source-order fragment indices to layout
    /// indices. Keep the fragments themselves in their original allocation.
    fn order_runs(&mut self, data: Option<&'static str>) -> Option<Vec<u32>> {
        let mut sub = self.subsections.take()?;
        if let Some(data) = data {
            self.join_mappings(&mut sub, data);
        }
        if sub.switches.is_sorted_by_key(|&(_, n)| n) {
            self.map_events.sort_by_key(|event| event.frag);
            return None;
        }
        let nop = self.nop_state.take();
        self.end_run();
        self.nop_state = nop;
        let mut runs = Vec::with_capacity(sub.switches.len() + 1);
        let (mut start, mut number) = (0, 0);
        for (at, n) in sub.switches {
            runs.push((number, start..at));
            (start, number) = (at, n);
        }
        runs.push((number, start..self.next_frag_index()));
        runs.sort_by_key(|&(n, _)| n);
        let mut dest = vec![0; self.frags.len()];
        let mut order = Vec::with_capacity(self.frags.len());
        let mut marks = Vec::new();
        let mut slot = 0;
        for (_, range) in runs {
            for old in range {
                let new = order.len() as u32;
                if !self.arch_marks.is_empty() {
                    let arch = self.arch_slot(old as usize);
                    if arch != slot {
                        marks.push((new, arch));
                        slot = arch;
                    }
                }
                dest[old as usize] = new;
                order.push(old);
            }
        }
        self.arch_marks = marks;
        // Apply the inverse permutation one cycle at a time.
        for start in 0..order.len() {
            let mut i = start;
            while order[i] as usize != start {
                let j = order[i] as usize;
                self.frags.swap(i, j);
                order[i] = i as u32;
                i = j;
            }
            order[i] = i as u32;
        }
        for event in &mut self.map_events {
            event.frag = dest[event.frag as usize];
        }
        self.map_events.sort_by_key(|event| event.frag);
        Some(dest)
    }
}

impl Assembler {
    pub(crate) fn order_subsections(&mut self) {
        let mut moves = HashMap::new();
        let data = self
            .mapping_names_for(&self.arch_state)
            .map(|(_, _, data)| data);
        for section in &mut self.sections {
            if let Some(indices) = section.order_runs(data) {
                moves.insert(section.id, indices);
            }
        }
        if moves.is_empty() {
            return;
        }
        let remap = |section: SectionId, index: &mut u32| {
            if let Some(dest) = moves.get(&section) {
                *index = dest[*index as usize];
            }
        };
        for i in 0..self.symbols.len() {
            if let SymbolValue::Label { section, frag } =
                &mut self.symbols.get_mut(SymbolId(i as u32)).value
            {
                remap(*section, frag);
            }
        }
        for (section, frag) in &mut self.align_tests {
            remap(*section, frag);
        }
        #[cfg(feature = "aarch64")]
        for (section, frag) in &mut self.movprfx {
            remap(*section, frag);
        }
        for (section, frag, ..) in &mut self.mark_tests {
            remap(*section, frag);
        }
        for field in &mut self.coff.indices {
            remap(field.section, &mut field.fragment);
        }
        for (section, rows) in &mut self.dwarf.line.sequences {
            if moves.contains_key(section) {
                for row in rows.iter_mut() {
                    remap(*section, &mut row.pos.1);
                }
                rows.sort_by_key(|row| row.pos.1);
            }
        }
        for (_, _, pos) in &mut self.dwarf.line.source.labels {
            remap(pos.0, &mut pos.1);
        }
        self.dwarf
            .cfi
            .remap_positions(|pos| remap(pos.0, &mut pos.1));
    }
}
