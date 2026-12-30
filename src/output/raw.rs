//! Flat binary output at the addresses assigned by layout.

use super::OutputError;
use crate::assembler::Assembler;
use crate::section::{Section, SectionKind};

fn chosen(asm: &Assembler) -> impl Iterator<Item = &Section> {
    let alloc_only = asm.flat_alloc_only();
    asm.sections
        .iter()
        .filter(move |s| s.size > 0 && (!alloc_only || s.flags.alloc))
}

/// The address the image's first byte is loaded at.
/// Not API.
#[doc(hidden)]
pub fn image_start(asm: &Assembler) -> u64 {
    // NASM's ORG is the image origin before section alignment. Other
    // dialects follow objcopy and start at the first allocated address,
    // including the 8-bit dialect's explicit section ORG.
    if asm.options.dialect == crate::lexer::Dialect::Nasm {
        asm.options.base_addr
    } else {
        chosen(asm).map(|s| s.addr).min().unwrap_or(0)
    }
}

/// Builds a flat image, including leading alignment and gaps between
/// sections. Trailing uninitialized storage occupies no file space.
pub fn build(asm: &Assembler) -> Result<Vec<u8>, OutputError> {
    build_image(asm, None)
}

pub(super) fn build_image(asm: &Assembler, limit: Option<u64>) -> Result<Vec<u8>, OutputError> {
    if asm.options.relocatable {
        return Err(OutputError::Unsupported(
            "flat output requires absolute layout".into(),
        ));
    }
    let mut sections: Vec<_> = chosen(asm).collect();
    sections.sort_unstable_by_key(|s| s.addr);
    let lo = image_start(asm);
    let mut hi = lo;
    let mut end = lo;
    for s in &sections {
        if s.addr < end {
            return Err(OutputError::Unsupported(format!(
                "section `{}` at {:#x} overlaps the preceding section ending at {end:#x}",
                asm.interner.get(s.name),
                s.addr
            )));
        }
        end = s
            .addr
            .checked_add(s.size)
            .ok_or_else(|| OutputError::Unsupported("flat image address overflow".into()))?;
        if s.kind != SectionKind::Nobits {
            hi = end;
        }
    }
    if limit.is_some_and(|max| hi > max) {
        return Err(OutputError::Unsupported(format!(
            "image ending at {hi:#x} exceeds the Intel HEX address range"
        )));
    }
    let too_large = || OutputError::Unsupported("flat image too large".into());
    let len = usize::try_from(hi - lo).map_err(|_| too_large())?;
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| too_large())?;
    out.resize(len, 0);
    for s in sections {
        if s.kind != SectionKind::Nobits {
            let bytes = asm.section_bytes(s.id);
            let at = (s.addr - lo) as usize;
            out[at..at + bytes.len()].copy_from_slice(&bytes);
        }
    }
    Ok(out)
}
