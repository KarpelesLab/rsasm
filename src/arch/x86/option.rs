//! GNU x86 switches that affect syntax or instruction encoding.

use crate::arch::{ArchState, Syntax};

pub(super) const OMIT_LOCK: u64 = 1 << 6;
pub(super) const FENCE_AS_LOCK_ADD: u64 = 1 << 7;
pub(super) const UNALIGNED_MOVES: u64 = 1 << 8;
pub(super) const ADD_BND: u64 = 1 << 9;
pub(super) const OPTIMIZE: u64 = 1 << 10;
pub(super) const SPEED: u64 = 1 << 11;
pub(super) const SIZE: u64 = 1 << 12;
pub(super) const SHARED: u64 = 1 << 13;

/// Level of optional x86 instruction rewrites.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum X86Optimization {
    /// Preserve original instructions (the default).
    Off,
    /// Basic rewrites, as requested by `-O` and `-O1`.
    Basic,
    /// Prefer speed, as requested by `-O2`.
    Speed,
    /// Prefer shorter instructions, as requested by `-Os`.
    Size,
}

/// GNU x86 options for [`crate::arch::TargetFlag::X86`].
#[derive(Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum X86Flag {
    /// Select optional instruction rewrites.
    Optimize(X86Optimization),
    /// Set operand order. GNU as requires register prefixes unless
    /// `-mnaked-reg` is also present.
    Syntax(Syntax),
    /// Make percent signs optional on register names.
    NakedReg,
    /// Allow the EIZ and RIZ pseudo-index registers.
    IndexReg,
    /// Drop explicit LOCK prefixes after validating the instruction.
    OmitLockPrefix(bool),
    /// Encode LFENCE, MFENCE and SFENCE as a locked stack operation.
    FenceAsLockAdd(bool),
    /// Use the unaligned forms of aligned SIMD moves.
    UnalignedVectorMove,
    /// Attach MPX BND prefixes to near branches.
    AddBndPrefix,
    /// Leave jumps to preemptible globals to the dynamic linker.
    Shared,
}

impl X86Flag {
    /// Parse one GNU x86 option, leaving unrelated options to the caller.
    pub fn parse(arg: &str) -> Result<Option<Self>, String> {
        let Some(s) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')) else {
            return Ok(None);
        };
        let yes_no = |value: &str| match value.to_ascii_lowercase().as_str() {
            "yes" => Ok(true),
            "no" => Ok(false),
            _ => Err(format!("invalid `{arg}`, expected yes or no")),
        };
        Ok(Some(match s {
            "O0" => Self::Optimize(X86Optimization::Off),
            "O" | "O1" => Self::Optimize(X86Optimization::Basic),
            "O2" | "O3" => Self::Optimize(X86Optimization::Speed),
            "Os" => Self::Optimize(X86Optimization::Size),
            "mnaked-reg" => Self::NakedReg,
            "mindex-reg" => Self::IndexReg,
            "muse-unaligned-vector-move" => Self::UnalignedVectorMove,
            "madd-bnd-prefix" => Self::AddBndPrefix,
            "mshared" => Self::Shared,
            _ => match s.split_once('=') {
                Some(("msyntax", "att")) => Self::Syntax(Syntax::Att),
                Some(("msyntax", "intel")) => Self::Syntax(Syntax::Intel),
                Some(("msyntax", _)) => {
                    return Err(format!("invalid `{arg}`, expected att or intel"));
                }
                Some(("momit-lock-prefix", v)) => Self::OmitLockPrefix(yes_no(v)?),
                Some(("mfence-as-lock-add", v)) => Self::FenceAsLockAdd(yes_no(v)?),
                _ => return Ok(None),
            },
        }))
    }

    pub(crate) fn flag(&self) -> &'static str {
        match self {
            Self::Optimize(X86Optimization::Off) => "-O0",
            Self::Optimize(X86Optimization::Basic) => "-O1",
            Self::Optimize(X86Optimization::Speed) => "-O2",
            Self::Optimize(X86Optimization::Size) => "-Os",
            Self::Syntax(Syntax::Att) => "-msyntax=att",
            Self::Syntax(Syntax::Intel) => "-msyntax=intel",
            Self::NakedReg => "-mnaked-reg",
            Self::IndexReg => "-mindex-reg",
            Self::OmitLockPrefix(true) => "-momit-lock-prefix=yes",
            Self::OmitLockPrefix(false) => "-momit-lock-prefix=no",
            Self::FenceAsLockAdd(true) => "-mfence-as-lock-add=yes",
            Self::FenceAsLockAdd(false) => "-mfence-as-lock-add=no",
            Self::UnalignedVectorMove => "-muse-unaligned-vector-move",
            Self::AddBndPrefix => "-madd-bnd-prefix",
            Self::Shared => "-mshared",
        }
    }

    pub(super) fn apply(self, state: &mut ArchState) {
        let (mask, enabled) = match self {
            Self::Optimize(level) => {
                state.features &= !(OPTIMIZE | SPEED | SIZE);
                state.features |= match level {
                    X86Optimization::Off => 0,
                    X86Optimization::Basic => OPTIMIZE,
                    X86Optimization::Speed => OPTIMIZE | SPEED,
                    X86Optimization::Size => OPTIMIZE | SIZE,
                };
                return;
            }
            Self::Syntax(syntax) => {
                state.syntax = syntax;
                state.intel_register_prefix = state.features & super::ATT_NOPREFIX == 0;
                return;
            }
            Self::NakedReg => {
                state.intel_register_prefix = false;
                (super::ATT_NOPREFIX, true)
            }
            Self::IndexReg => (super::ALLOW_INDEX_REG, true),
            Self::OmitLockPrefix(enable) => (OMIT_LOCK, enable),
            Self::FenceAsLockAdd(enable) => (FENCE_AS_LOCK_ADD, enable),
            Self::UnalignedVectorMove => (UNALIGNED_MOVES, true),
            Self::AddBndPrefix => (ADD_BND, true),
            Self::Shared => (SHARED, true),
        };
        if enabled {
            state.features |= mask;
        } else {
            state.features &= !mask;
        }
    }
}
