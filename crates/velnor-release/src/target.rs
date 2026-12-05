// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::macos_version::MacosVersion;
use crate::velnor_config::Libc;

pub const DEFAULT_MACOS_DEPLOYMENT_TARGET: &str = "11.0";
pub const MACOS_RUNNER: &str = "macos-15";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseRunners {
    Ubuntu2604,
    BelowHelperGate,
}

impl ReleaseRunners {
    #[must_use]
    pub const fn hosted(self) -> &'static str {
        match self {
            Self::Ubuntu2604 => "ubuntu-26.04",
            Self::BelowHelperGate => "ubuntu-latest",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildPath {
    Zigbuild,
    Native,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReleaseTarget {
    LinuxX64,
    LinuxArm64,
    MacosArm64,
    MacosX64,
}

impl ReleaseTarget {
    pub const ALL: [Self; 4] = [
        Self::LinuxX64,
        Self::LinuxArm64,
        Self::MacosArm64,
        Self::MacosX64,
    ];
    pub const DEFAULT: [Self; 3] = [Self::LinuxX64, Self::LinuxArm64, Self::MacosArm64];

    #[must_use]
    pub const fn file_suffix(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x64",
            Self::LinuxArm64 => "linux-arm64",
            Self::MacosArm64 => "macos-arm64",
            Self::MacosX64 => "macos-x64",
        }
    }

    #[must_use]
    pub const fn runner(self, runners: ReleaseRunners) -> &'static str {
        match (runners, self) {
            (ReleaseRunners::Ubuntu2604, Self::LinuxArm64) => "ubuntu-26.04-arm",
            (ReleaseRunners::Ubuntu2604, _) => "ubuntu-26.04",
            (ReleaseRunners::BelowHelperGate, Self::LinuxArm64) => "ubuntu-24.04-arm",
            (ReleaseRunners::BelowHelperGate, _) => "ubuntu-24.04",
        }
    }

    #[must_use]
    pub const fn triple(self, libc: Libc) -> &'static str {
        match (self, libc) {
            (Self::LinuxX64, Libc::Musl) => "x86_64-unknown-linux-musl",
            (Self::LinuxX64, Libc::Gnu) => "x86_64-unknown-linux-gnu",
            (Self::LinuxArm64, Libc::Musl) => "aarch64-unknown-linux-musl",
            (Self::LinuxArm64, Libc::Gnu) => "aarch64-unknown-linux-gnu",
            (Self::MacosArm64, _) => "aarch64-apple-darwin",
            (Self::MacosX64, _) => "x86_64-apple-darwin",
        }
    }

    #[must_use]
    pub const fn is_linux(self) -> bool {
        matches!(self, Self::LinuxX64 | Self::LinuxArm64)
    }

    #[must_use]
    pub const fn is_macos(self) -> bool {
        matches!(self, Self::MacosArm64 | Self::MacosX64)
    }

    #[must_use]
    pub fn macos_minimum(self) -> Option<MacosVersion> {
        match self {
            Self::MacosArm64 => Some(MacosVersion {
                major: 11,
                minor: 0,
            }),
            Self::MacosX64 => Some(MacosVersion {
                major: 10,
                minor: 12,
            }),
            Self::LinuxX64 | Self::LinuxArm64 => None,
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|target| target.file_suffix() == name)
    }
}
