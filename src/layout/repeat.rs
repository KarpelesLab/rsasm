//! Size repeated NASM instructions without reparsing or cloning one
//! instruction per copy. Only PC-relative fields depend on the copy.
use super::*;
use crate::section::Variant;

impl Assembler {
    pub(super) fn size_repeat(&mut self, si: usize, fi: usize, off: u64) -> u64 {
        let FragKind::Repeat {
            count,
            patterns,
            runs,
            resolved,
        } = &mut self.sections[si].frags[fi].kind
        else {
            unreachable!()
        };
        let count = *count;
        let previous = *resolved;
        let variants = std::mem::take(patterns);
        let mut choices = std::mem::take(runs);
        choices.clear();
        let max_stride = variants.last().unwrap().bytes.len();
        if let Some(n) = self.eval_absolute_quiet(count)
            && n > 0
            && Self::nasm_repeat_size(n, max_stride).is_ok()
        {
            let n = n as u32;
            if variants.len() == 1 || previous == 0 {
                choices.push((0, n));
            } else {
                self.choose_repeat(si, fi, off, n, &variants, &mut choices);
            }
        }
        let size = choices
            .iter()
            .map(|&(i, n)| variants[i].bytes.len() as u64 * u64::from(n))
            .sum();
        let FragKind::Repeat {
            patterns,
            runs,
            resolved,
            ..
        } = &mut self.sections[si].frags[fi].kind
        else {
            unreachable!()
        };
        *patterns = variants;
        *runs = choices;
        *resolved = size;
        size
    }

    fn choose_repeat(
        &mut self,
        si: usize,
        fi: usize,
        off: u64,
        n: u32,
        patterns: &[Variant],
        runs: &mut Vec<(usize, u32)>,
    ) {
        let section = SectionId(si as u32);
        let long = patterns.len() - 1;
        // A direct x86 branch has a short and a near form. Walk from
        // the target end of the sequence. Widening a branch then leaves
        // the reaches already decided unchanged. For a forward label the
        // previous layout gives its distance from the end of the block.
        if let [f] = patterns[0].fixups.as_slice()
            && f.kind.pcrel
            && f.kind.class == crate::reloc::RelocClass::Branch
        {
            let Some(value) =
                self.fixup_value(f.expr, &f.kind, section, fi, off + u64::from(f.offset))
            else {
                runs.push((long, n));
                return;
            };
            let forward = self
                .eval_ref(f.expr)
                .ok()
                .and_then(|v| v.plus)
                .is_some_and(|id| {
                    matches!(self.symbols.get(id).value,
                    SymbolValue::Label { section: s, frag } if s == section && frag as usize > fi)
                });
            let short = patterns[0].bytes.len() as i128;
            let near = patterns[long].bytes.len() as i128;
            let (lo, hi) = f.kind.range();
            // Normalize the direction so each copy increases the distance.
            // This also covers a label plus an addend pointing into the block.
            let (start, min, max) = if forward {
                (
                    i128::from(value) + short - i128::from(self.sections[si].frags[fi].size()),
                    lo,
                    hi,
                )
            } else {
                (-i128::from(value), -hi, -lo)
            };
            let before = ((min - start).max(0) + near - 1) / near;
            let before = before.min(i128::from(n));
            let here = start + before * near;
            let middle = if here > max {
                0
            } else {
                ((max - here) / short + 1).min(i128::from(n) - before)
            };
            let after = i128::from(n) - before - middle;
            for (choice, copies) in [(long, before), (0, middle), (long, after)] {
                if copies > 0 {
                    runs.push((choice, copies as u32));
                }
            }
            if forward {
                runs.reverse();
            }
            return;
        }
        // All copies of an immediate use the same expression, including
        // the value of $ at the start of TIMES. Recheck it every pass.
        let choice = patterns[..long]
            .iter()
            .position(|v| {
                v.fixups.iter().all(|f| {
                    self.fixup_value(f.expr, &f.kind, section, fi, off + u64::from(f.offset))
                        .is_some_and(|value| f.kind.fits(i128::from(value)))
                })
            })
            .unwrap_or(long);
        runs.push((choice, n));
    }
}

/// A compact iterator over the sites of a group of identical fields.
pub(super) struct Fields {
    pub start: u32,
    pub copies: u32,
    pub stride: u32,
    pub fixups: Vec<Fixup>,
}

impl Fields {
    pub fn sites(&self) -> impl Iterator<Item = (u32, Fixup)> + '_ {
        (0..self.copies).flat_map(|n| {
            let base = self.start + n * self.stride;
            self.fixups.iter().map(move |f| (base, *f))
        })
    }
}
