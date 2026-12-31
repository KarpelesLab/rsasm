//! GNU MSP430 command-line options, kept in the target state so each
//! assembler instance has its own settings.

use super::Isa;
use crate::arch::ArchState;

/// A comma-separated set of MSP430 CPU errata.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Msp430Errata(u8);

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum Issue {
    Cpu4,
    Cpu8,
    Cpu11,
    Cpu12,
    Cpu13,
    Cpu19,
}

impl Msp430Errata {
    /// Parse CPU4, CPU8, CPU11, CPU12, CPU13 or CPU19 in either case.
    pub fn parse(list: &str) -> Result<Self, String> {
        let mut mask = 0;
        for name in list.split(',') {
            let issue = match name.to_ascii_lowercase().as_str() {
                "cpu4" => Issue::Cpu4,
                "cpu8" => Issue::Cpu8,
                "cpu11" => Issue::Cpu11,
                "cpu12" => Issue::Cpu12,
                "cpu13" => Issue::Cpu13,
                "cpu19" => Issue::Cpu19,
                _ => return Err(format!("unknown MSP430 erratum `{name}`")),
            };
            mask |= 1 << issue as u8;
        }
        Ok(Self(mask))
    }
}

impl Issue {
    pub(super) fn fix(self, features: u64) -> bool {
        features & (1 << (FIX_SHIFT + self as u8)) != 0
    }

    pub(super) fn warn(self, features: u64) -> bool {
        features & (1 << (WARN_SHIFT + self as u8)) != 0
    }
}

/// A GNU MSP430 option for [`crate::arch::TargetFlag::Msp430`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum Msp430Flag {
    /// The core selected by `-mmcu=` and the TI device table.
    Mcu(Isa),
    /// `-mn` or `-mN`, insert NOPs around changes to the interrupt enable bit.
    InterruptNops(bool),
    /// `-my` or `-mY`, report missing or inserted interrupt NOPs.
    WarnInterruptNops(bool),
    /// `-mu` or `-mU`, include possible interrupt state changes.
    UnknownInterruptNops(bool),
    /// `-msilicon-errata=`, insert workarounds or reject unsafe operands.
    FixErrata(Msp430Errata),
    /// `-msilicon-errata-warn=`, report unsafe instructions.
    WarnErrata(Msp430Errata),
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
pub(super) const INSERT_NOP: u64 = 1 << 4;
pub(super) const WARN_NOP: u64 = 1 << 5;
pub(super) const UNKNOWN_NOP: u64 = 1 << 6;
const FIX_SHIFT: u8 = 8;
const WARN_SHIFT: u8 = 16;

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
            Some("mn") => Self::InterruptNops(true),
            Some("mN") => Self::InterruptNops(false),
            Some("my") => Self::WarnInterruptNops(true),
            Some("mY") => Self::WarnInterruptNops(false),
            Some("mu") => Self::UnknownInterruptNops(true),
            Some("mU") => Self::UnknownInterruptNops(false),
            Some(s) if s.starts_with("msilicon-errata=") => {
                Self::FixErrata(Msp430Errata::parse(&s["msilicon-errata=".len()..])?)
            }
            Some(s) if s.starts_with("msilicon-errata-warn=") => {
                Self::WarnErrata(Msp430Errata::parse(&s["msilicon-errata-warn=".len()..])?)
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
        let toggle = |state: &mut ArchState, mask: u64, enabled| {
            if enabled {
                state.features |= mask;
            } else {
                state.features &= !mask;
            }
        };
        // Every object must satisfy all of its input data-region assumptions.
        // GNU as accumulates these, including when the flag appears twice.
        state.features |= match self {
            Self::Mcu(isa) => return target.isa.set(isa),
            Self::InterruptNops(on) => return toggle(state, INSERT_NOP, on),
            Self::WarnInterruptNops(on) => return toggle(state, WARN_NOP, on),
            Self::UnknownInterruptNops(on) => return toggle(state, UNKNOWN_NOP, on),
            Self::FixErrata(issues) => u64::from(issues.0) << FIX_SHIFT,
            Self::WarnErrata(issues) => u64::from(issues.0) << WARN_SHIFT,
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
            Self::InterruptNops(true) => "-mn",
            Self::InterruptNops(false) => "-mN",
            Self::WarnInterruptNops(true) => "-my",
            Self::WarnInterruptNops(false) => "-mY",
            Self::UnknownInterruptNops(true) => "-mu",
            Self::UnknownInterruptNops(false) => "-mU",
            Self::FixErrata(_) => "-msilicon-errata=",
            Self::WarnErrata(_) => "-msilicon-errata-warn=",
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
