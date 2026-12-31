//! GNU AVR assembler options.

use super::{Avr, isa};
use crate::arch::ArchState;

pub(super) const GCC_ISR: u64 = 1;
pub(super) const ALL: u64 = 2;
pub(super) const RMW: u64 = 4;
pub(super) const NO_SKIP_BUG: u64 = 8;
pub(super) const NO_WRAP: u64 = 16;

/// GNU AVR assembler options for [`crate::arch::TargetFlag::Avr`].
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum AvrFlag {
    /// AVR family or device name in the MCU table.
    Mcu(&'static str),
    /// Enable GCC's `__gcc_isr` pseudo-instruction.
    GccIsr,
    /// Permit all opcode forms and addressing modes.
    AllOpcodes,
    /// Enable XCH, LAC, LAS and LAT.
    ReadModifyWrite,
    /// Suppress warnings about skipping two-word instructions.
    NoSkipBug,
    /// Reject out-of-range RJMP and RCALL even on small cores.
    NoWrap,
    /// Prepare ELF objects for linker relaxation.
    LinkRelax(bool),
    /// Treat `$` as a name character.
    NoDollarSeparator,
}

impl AvrFlag {
    /// Parse a command-line argument. Only known AVR family and device
    /// names select an AVR MCU, since MSP430 also accepts `-mmcu=`.
    pub fn parse(arg: &str) -> Option<Self> {
        Some(
            match arg.strip_prefix("--").or_else(|| arg.strip_prefix('-'))? {
                "mgcc-isr" => Self::GccIsr,
                "mall-opcodes" => Self::AllOpcodes,
                "mrmw" => Self::ReadModifyWrite,
                "mno-skip-bug" => Self::NoSkipBug,
                "mno-wrap" => Self::NoWrap,
                "mlink-relax" => Self::LinkRelax(true),
                "mno-link-relax" => Self::LinkRelax(false),
                "mno-dollar-line-separator" => Self::NoDollarSeparator,
                arg => Self::Mcu(isa::lookup(arg.strip_prefix("mmcu=")?)?.name),
            },
        )
    }

    pub(crate) fn flag(self) -> &'static str {
        match self {
            Self::Mcu(_) => "-mmcu=",
            Self::GccIsr => "-mgcc-isr",
            Self::AllOpcodes => "-mall-opcodes",
            Self::ReadModifyWrite => "-mrmw",
            Self::NoSkipBug => "-mno-skip-bug",
            Self::NoWrap => "-mno-wrap",
            Self::LinkRelax(true) => "-mlink-relax",
            Self::LinkRelax(false) => "-mno-link-relax",
            Self::NoDollarSeparator => "-mno-dollar-line-separator",
        }
    }

    pub(super) fn apply(self, state: &mut ArchState, target: &Avr) -> bool {
        match self {
            Self::Mcu(name) => {
                return isa::lookup(name).is_some_and(|mcu| target.select_mcu(mcu).is_ok());
            }
            Self::GccIsr => state.features |= GCC_ISR,
            Self::AllOpcodes => state.features |= ALL,
            Self::ReadModifyWrite => state.features |= RMW,
            Self::NoSkipBug => state.features |= NO_SKIP_BUG,
            Self::NoWrap => state.features |= NO_WRAP,
            Self::LinkRelax(on) => target.relax.set(on),
            Self::NoDollarSeparator => target.dollar_separator.set(false),
        }
        true
    }
}
