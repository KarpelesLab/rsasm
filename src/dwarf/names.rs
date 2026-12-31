//! DWARF 5 section 6.1.1, the name index for one generated compilation unit.

use super::Pos;
use super::emit::Blob;
use crate::assembler::Assembler;
use crate::section::SectionFlags;
use crate::source::Span;
use std::collections::BTreeMap;

const DW_IDX_DIE_OFFSET: u64 = 3;
const DW_IDX_PARENT: u64 = 4;
const DW_FORM_REF4: u64 = 0x13;
const DW_FORM_REF8: u64 = 0x14;
const DW_FORM_FLAG_PRESENT: u64 = 0x19;

pub(super) struct NameEntry<'a> {
    pub name: &'a str,
    pub string: u64,
    pub die: u64,
    pub tag: u64,
}

fn hash_ascii(name: &str) -> u32 {
    name.bytes().fold(5381u32, |h, c| {
        h.wrapping_mul(33)
            .wrapping_add(c.to_ascii_lowercase() as u32)
    })
}

impl Assembler {
    pub(super) fn emit_debug_names(&mut self, unit: Pos, strings: Pos, names: Vec<NameEntry<'_>>) {
        let mut grouped = BTreeMap::<_, Vec<_>>::new();
        for entry in names {
            grouped.entry(entry.name).or_default().push(entry);
        }

        // Equal names share an entry list. Names with the same bucket must
        // be contiguous. DWARF permits a linear table without hashes, which
        // avoids applying ASCII folding rules to Unicode names.
        let mut names: Vec<_> = grouped.into_values().collect();
        let mut buckets = Vec::new();
        let mut hashes = Vec::new();
        if !names.is_empty() && names.iter().all(|list| list[0].name.is_ascii()) {
            let n = names.len();
            buckets.resize(n, 0);
            names.sort_by_cached_key(|list| hash_ascii(list[0].name) as usize % n);
            for (i, list) in names.iter().enumerate() {
                let hash = hash_ascii(list[0].name);
                let bucket = &mut buckets[hash as usize % n];
                if *bucket == 0 {
                    *bucket = i as u64 + 1;
                }
                hashes.push(hash);
            }
        }

        let endian = self.target().endian();
        let mut out = Blob::new(endian);
        let length = out.start_unit(self.options.dwarf64);
        let mut abbrev = Blob::new(endian);
        let mut entries = Blob::new(endian);
        let mut offsets = Vec::new();
        let mut tags = BTreeMap::new();
        for list in &names {
            offsets.push(entries.len());
            for entry in list {
                let code = tags.len() as u64 + 1;
                let code = tags.entry(entry.tag).or_insert_with(|| {
                    abbrev.uleb(code);
                    abbrev.uleb(entry.tag);
                    abbrev.uleb(DW_IDX_DIE_OFFSET);
                    abbrev.uleb(if length.width == 8 {
                        DW_FORM_REF8
                    } else {
                        DW_FORM_REF4
                    });
                    // All of the indexed DIEs are direct children of the CU.
                    abbrev.uleb(DW_IDX_PARENT);
                    abbrev.uleb(DW_FORM_FLAG_PRESENT);
                    abbrev.uleb(0);
                    abbrev.uleb(0);
                    code
                });
                entries.uleb(*code);
                entries.int(entry.die, length.width);
            }
            entries.uleb(0);
        }
        abbrev.uleb(0);

        out.int(5, 2);
        out.int(0, 2);
        out.int(1, 4); // compilation_unit_count
        out.int(0, 4); // local_type_unit_count
        out.int(0, 4); // foreign_type_unit_count
        out.int(buckets.len() as u64, 4);
        out.int(names.len() as u64, 4);
        out.int(abbrev.len(), 4);
        out.int(0, 4); // augmentation_string_size
        self.dwarf_offset(&mut out, unit, 0);
        for first in buckets {
            out.int(first, 4);
        }
        for hash in hashes {
            out.int(hash as u64, 4);
        }
        for list in names {
            self.dwarf_offset(&mut out, strings, list[0].string);
        }
        for offset in offsets {
            out.int(offset, length.width);
        }
        out.bytes.extend(abbrev.bytes);
        out.bytes.extend(entries.bytes);
        out.align(0, 4, 0);
        length.finish(&mut out);
        let section = self.dwarf_section(".debug_names", SectionFlags::default(), 0, 4);
        self.push_blob(section, out, Span::DUMMY);
    }
}
