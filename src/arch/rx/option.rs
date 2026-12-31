//! CC-RX PID and fast-interrupt register options (R20UT3248EJ0115,
//! Table 2.13 and §5.1.10).

use crate::arch::ArchState;

/// RX assembler options controlling position-independent data access.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum RxFlag {
    /// Mark the ELF object as using position-independent data.
    Pid,
    /// Reserve the PID register for a caller, allowing substitute names.
    NoUsePidRegister,
    /// Number of fast-interrupt registers, from zero to four.
    FintRegister(u8),
}

pub(super) const PID: u64 = 1 << 3;
const NO_USE: u64 = 1 << 4;
const FINT_MASK: u64 = 7;

impl RxFlag {
    /// Parse a CC-RX argument or GNU as's `--mpid`.
    pub fn parse(arg: &str) -> Result<Option<Self>, String> {
        let Some(s) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-')) else {
            return Ok(None);
        };
        if let Some(value) = s.strip_prefix("fint_register=") {
            let [n @ b'0'..=b'4'] = value.as_bytes() else {
                return Err("`-fint_register=` takes a number from 0 to 4".into());
            };
            return Ok(Some(Self::FintRegister(n - b'0')));
        }
        Ok(Some(match s {
            // Offset width selects code generation in the compiler.
            // Assembly already specifies the actual access sequence.
            "pid" | "pid=16" | "pid=32" | "mpid" => Self::Pid,
            "nouse_pid_register" => Self::NoUsePidRegister,
            _ if s.starts_with("pid=") => return Err("expected -pid, -pid=16 or -pid=32".into()),
            _ => return Ok(None),
        }))
    }

    pub(crate) fn flag(self) -> &'static str {
        match self {
            Self::Pid => "-pid",
            Self::NoUsePidRegister => "-nouse_pid_register",
            Self::FintRegister(_) => "-fint_register=",
        }
    }

    pub(super) fn apply(self, state: &mut ArchState) -> bool {
        match self {
            Self::Pid => state.features |= PID,
            Self::NoUsePidRegister => state.features |= NO_USE,
            Self::FintRegister(n @ 0..=4) => {
                state.features = (state.features & !FINT_MASK) | u64::from(n);
            }
            Self::FintRegister(_) => return false,
        }
        true
    }
}

pub(super) fn reserved(state: &ArchState) -> bool {
    state.features & NO_USE != 0
}

pub(super) fn pid_register(state: &ArchState) -> Option<u8> {
    (state.features & (PID | NO_USE) != 0).then_some(13 - (state.features & FINT_MASK) as u8)
}
