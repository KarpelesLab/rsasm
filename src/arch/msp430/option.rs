//! GNU MSP430 command-line options, kept in the target state so each
//! assembler instance has its own settings.

use super::Isa;
use crate::arch::ArchState;

/// A GNU MSP430 option for [`crate::arch::TargetFlag::Msp430`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Msp430Flag {
    /// The core selected by `-mmcu=` and the TI device table.
    Mcu(Isa),
    /// `-mQ`, shorten reachable branches and eligible MOVX.A instructions.
    Relax,
    /// `-mP`, accept polymorphic branches (already enabled by default).
    Polymorphs,
    /// `-ml`, use large code and data models.
    Large,
    /// `-mdata-region=lower`, all data fits in the low 64 KiB.
    Lower,
    /// `-mdata-region=upper`, enable high-memory startup routines.
    Upper,
    /// `-mdata-region=either`, the linker can place data in either region.
    Either,
    /// `-mdata-region=none`, allow high data without requesting its startup routines.
    Unplaced,
}

pub(super) const LARGE: u64 = 1;
pub(super) const ANY_REGION: u64 = 2;
pub(super) const HIGH_STARTUP: u64 = 4;
pub(super) const RELAX: u64 = 8;

impl Msp430Flag {
    /// Parse a command-line argument, returning `None` for an unrelated flag.
    pub fn parse(arg: &str) -> Result<Option<Self>, String> {
        let arg = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-'));
        Ok(Some(match arg {
            Some(s) if s.starts_with("mmcu=") => {
                let name = &s["mmcu=".len()..];
                let cpu = Isa::device(&name.to_ascii_lowercase())
                    .ok_or_else(|| format!("unknown MSP430 device `{name}`"))?;
                Self::Mcu(cpu)
            }
            Some("mQ") => Self::Relax,
            Some("mP") => Self::Polymorphs,
            Some("ml") => Self::Large,
            Some("mdata-region=lower") => Self::Lower,
            Some("mdata-region=upper") => Self::Upper,
            Some("mdata-region=either") => Self::Either,
            Some("mdata-region=none") => Self::Unplaced,
            Some(s) if s.starts_with("mdata-region=") => {
                return Err("`-mdata-region=` expects lower, upper, either or none".into());
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn apply(self, state: &mut ArchState, target: &super::Msp430) {
        // Every object must satisfy all of its input data-region assumptions.
        // GNU as accumulates these, including when the flag appears twice.
        state.features |= match self {
            Self::Mcu(isa) => return target.isa.set(isa),
            Self::Relax => RELAX,
            Self::Polymorphs => 0,
            Self::Large => LARGE,
            Self::Lower => 0,
            Self::Upper | Self::Either => ANY_REGION | HIGH_STARTUP,
            Self::Unplaced => ANY_REGION,
        };
    }

    pub(crate) fn flag(self) -> &'static str {
        match self {
            Self::Mcu(_) => "-mmcu=",
            Self::Relax => "-mQ",
            Self::Polymorphs => "-mP",
            Self::Large => "-ml",
            Self::Lower => "-mdata-region=lower",
            Self::Upper => "-mdata-region=upper",
            Self::Either => "-mdata-region=either",
            Self::Unplaced => "-mdata-region=none",
        }
    }
}
