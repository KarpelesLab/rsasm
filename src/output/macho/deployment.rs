//! Darwin target triples. An explicit version directive in the source
//! replaces the load command but leaves the target's unwind policy intact.
use super::{
    BuildVersion, CompactUnwind, Cpu, Deployment, LC_BUILD_VERSION, LC_VERSION_MIN_IPHONEOS,
    LC_VERSION_MIN_MACOSX, LC_VERSION_MIN_TVOS, LC_VERSION_MIN_WATCHOS,
};

/// The PLATFORM_* constants from mach-o/loader.h.
#[derive(Clone, Copy, Eq, PartialEq)]
#[repr(u32)]
pub(super) enum Platform {
    MacOs = 1,
    Ios = 2,
    TvOs = 3,
    WatchOs = 4,
    BridgeOs = 5,
    MacCatalyst = 6,
    IosSimulator = 7,
    TvOsSimulator = 8,
    WatchOsSimulator = 9,
    DriverKit = 10,
    XrOs = 11,
    XrSimulator = 12,
}

type Version = (u32, u32, u32);

impl Platform {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "macos" => Self::MacOs,
            "ios" => Self::Ios,
            "tvos" => Self::TvOs,
            "watchos" => Self::WatchOs,
            "bridgeos" => Self::BridgeOs,
            "macCatalyst" => Self::MacCatalyst,
            "iossimulator" => Self::IosSimulator,
            "tvossimulator" => Self::TvOsSimulator,
            "watchossimulator" => Self::WatchOsSimulator,
            "driverkit" => Self::DriverKit,
            "xros" => Self::XrOs,
            "xrsimulator" => Self::XrSimulator,
            _ => return None,
        })
    }

    fn command(self, version: Version) -> u32 {
        match self {
            Self::MacOs if version < (10, 14, 0) => LC_VERSION_MIN_MACOSX,
            Self::Ios | Self::IosSimulator if version < (12, 0, 0) => LC_VERSION_MIN_IPHONEOS,
            Self::TvOs | Self::TvOsSimulator if version < (12, 0, 0) => LC_VERSION_MIN_TVOS,
            Self::WatchOs | Self::WatchOsSimulator if version < (5, 0, 0) => LC_VERSION_MIN_WATCHOS,
            _ => LC_BUILD_VERSION,
        }
    }

    /// llvm-mc 22's minimum supported OS versions for 64-bit ARM.
    /// A Darwin kernel version has already selected a specific macOS.
    fn arm64_minimum(self) -> Version {
        match self {
            Self::MacOs => (11, 0, 0),
            Self::MacCatalyst | Self::IosSimulator | Self::TvOsSimulator => (14, 0, 0),
            Self::WatchOsSimulator => (7, 0, 0),
            Self::WatchOs => (26, 0, 0),
            Self::DriverKit => (20, 0, 0),
            _ => (0, 0, 0),
        }
    }
}

impl Deployment {
    pub(crate) fn of(cpu: Cpu, triple: Option<&str>) -> Result<Self, String> {
        let lower = triple.unwrap_or_default().to_ascii_lowercase();
        let mut parts = lower.split('-');
        let (os, suffix) = parts
            .find_map(|part| {
                let split = part
                    .find(|c: char| c.is_ascii_digit())
                    .unwrap_or(part.len());
                let (os, suffix) = part.split_at(split);
                (matches!(os, "darwin" | "macosx" | "visionos") || Platform::named(os).is_some())
                    .then_some((os, suffix))
            })
            .unwrap_or(("macos", ""));
        let environment = parts.next();
        let simulator = environment == Some("simulator");
        use Platform::*;
        let platform = match (os, environment) {
            ("ios", Some("macabi")) => MacCatalyst,
            ("ios", Some("simulator")) => IosSimulator,
            ("tvos", Some("simulator")) => TvOsSimulator,
            ("watchos", Some("simulator")) => WatchOsSimulator,
            ("xros" | "visionos", Some("simulator")) => XrSimulator,
            ("visionos", _) => XrOs,
            _ => Platform::named(os).unwrap_or(MacOs),
        };
        let version = parse_version(suffix, os == "darwin")?.map(|v| {
            let v = if cpu == Cpu::Arm64 && os != "darwin" {
                v.max(platform.arm64_minimum())
            } else {
                v
            };
            BuildVersion {
                command: platform.command(v),
                platform: platform as u32,
                minos: (v.0 << 16) | (v.1 << 8) | v.2,
                sdk: 0,
            }
        });
        let compact_unwind = match cpu {
            #[cfg(feature = "arm")]
            Cpu::Arm => None,
            Cpu::Arm64 => Some(CompactUnwind {
                dwarf_only: 0x0300_0000,
                without_eh_frame: true,
            }),
            Cpu::X86_64 | Cpu::I386 => {
                let compact = simulator
                    || matches!(platform, Ios | MacCatalyst | TvOs | XrOs)
                    || (platform == MacOs && version.is_some_and(|v| v.minos >= 0x000a_0600));
                compact.then_some(CompactUnwind {
                    dwarf_only: 0x0400_0000,
                    without_eh_frame: simulator,
                })
            }
        };
        Ok(Self {
            version,
            compact_unwind,
        })
    }
}

/// A Darwin kernel names macOS 10.(N-4) through Darwin 19, N-9 from
/// Darwin 20, then N+1 from Darwin 25 when macOS skipped from 15 to 26.
fn parse_version(suffix: &str, darwin: bool) -> Result<Option<Version>, String> {
    if suffix.is_empty() {
        return Ok(None);
    }
    let invalid = || format!("invalid Darwin deployment version `{suffix}`");
    let mut numbers = [0u32; 4];
    // LLVM accepts an optional fourth component, which the load command omits.
    for (i, part) in suffix.split('.').enumerate() {
        *numbers.get_mut(i).ok_or_else(invalid)? = part.parse().map_err(|_| invalid())?;
    }
    let [major, minor, patch, _] = numbers;
    if major == 0 {
        return Ok(None);
    }
    let v = match (darwin, major) {
        (true, 4..20) => (10, major - 4, 0),
        (true, 20..25) => (major - 9, 0, 0),
        (true, 25..) => (major.checked_add(1).ok_or_else(invalid)?, 0, 0),
        _ => (major, minor, patch),
    };
    if v.0 > 0xffff || v.1 > 0xff || v.2 > 0xff {
        return Err(format!(
            "Darwin deployment version `{suffix}` exceeds 65535.255.255"
        ));
    }
    Ok(Some(v))
}
