//! Named control and status registers and optional GNU-style checks.

use super::isa::{self, CSR_CHECK};
use super::isa_data::Ext;
use crate::arch::{ArchState, AsmCtx};
use crate::source::Span;

#[path = "csr_data.rs"]
mod data;

const RV32: u8 = 1;
const HYPERVISOR: u8 = 2;
const THEAD: u8 = 4;

/// Name, number, restrictions, any of these extensions, privileged
/// specification minor versions in which the register exists.
type Entry = (&'static str, u16, u8, &'static [Ext], std::ops::Range<u8>);

/// These three file attributes are independent of .option push/pop.
/// Leave the low byte for ELF flags and the high word for ISA state.
pub(super) fn set_version(state: &mut ArchState, tag: u32, value: u64) -> Result<(), String> {
    if state.used & isa::STARTED != 0 {
        return Err("privileged ELF attributes must precede all instructions".into());
    }
    if value > 255 {
        return Err("invalid RISC-V privileged specification version".into());
    }
    let shift = 8 + 4 * (tag - 8);
    state.used = (state.used & !(255 << shift)) | value << shift;
    Ok(())
}

fn version(state: &ArchState) -> (u8, u8, u8) {
    match (
        (state.used >> 8) as u8,
        (state.used >> 16) as u8,
        (state.used >> 24) as u8,
    ) {
        (0, 0, 0) => (1, 11, 0),
        specified => specified,
    }
}

pub(super) fn validate_version(cx: &mut AsmCtx<'_>, span: Span) -> Option<()> {
    match version(cx.state) {
        (1, 9, 1) | (1, 10..=13, 0) => Some(()),
        (major, minor, revision) => {
            cx.error(
                span,
                format!("unknown RISC-V privileged specification {major}.{minor}.{revision}"),
            );
            None
        }
    }
}

pub(super) fn lookup(cx: &mut AsmCtx<'_>, name: &str, span: Span) -> Option<u32> {
    let index = data::CSRS.binary_search_by_key(&name, |row| row.0).ok()?;
    let (_, number, flags, any, versions) = &data::CSRS[index];
    if cx.state.cpu_features[2] & CSR_CHECK != 0 {
        if flags & RV32 != 0 && cx.state.bits != 32 {
            cx.diags
                .warning(span, format!("CSR `{name}` requires RV32"));
        }
        if flags & HYPERVISOR != 0 && !isa::has(cx.state, Ext::H) {
            cx.diags
                .warning(span, format!("CSR `{name}` requires extension `h`"));
        }
        if flags & THEAD != 0 {
            cx.diags.warning(
                span,
                format!("CSR `{name}` requires extension `xtheadvector`"),
            );
        }
        if !any.is_empty() && !any.iter().any(|&ext| isa::has(cx.state, ext)) {
            let need = any
                .iter()
                .map(|&ext| isa::name(ext))
                .collect::<Vec<_>>()
                .join(" or ");
            cx.diags
                .warning(span, format!("CSR `{name}` requires extension `{need}`"));
        }
        let (_, minor, _) = version(cx.state);
        if !versions.contains(&minor) {
            cx.diags.warning(
                span,
                format!("CSR `{name}` is unavailable in privileged specification 1.{minor}"),
            );
        }
    }
    Some(u32::from(*number))
}

/// CSRRW[I] always writes. CSRRS[I] and CSRRC[I] leave the register
/// untouched when the source field is zero. This also covers numeric
/// CSR operands, which have no name to look up.
pub(super) fn check_write(cx: &mut AsmCtx<'_>, word: u32, span: Span) {
    if cx.state.cpu_features[2] & CSR_CHECK == 0 {
        return;
    }
    let csr = word >> 20;
    let source = (word >> 15) & 31;
    let operation = (word >> 12) & 3;
    if csr >> 10 == 3 && (operation == 1 || source != 0) {
        cx.diags
            .warning(span, format!("write to read-only CSR 0x{csr:03x}"));
    }
}
