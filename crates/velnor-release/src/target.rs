// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::velnor_config::Libc;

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
}

impl ReleaseTarget {
    pub const ALL: [Self; 3] = [Self::LinuxX64, Self::LinuxArm64, Self::MacosArm64];
    pub const DEFAULT: [Self; 3] = Self::ALL;

    #[must_use]
    pub const fn file_suffix(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x64",
            Self::LinuxArm64 => "linux-arm64",
            Self::MacosArm64 => "macos-arm64",
        }
    }

    #[must_use]
    pub const fn runner(self) -> &'static str {
        match self {
            Self::LinuxX64 => "ubuntu-24.04",
            Self::LinuxArm64 => "ubuntu-24.04-arm",
            Self::MacosArm64 => "macos-15",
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
        }
    }

    #[must_use]
    pub const fn is_linux(self) -> bool {
        matches!(self, Self::LinuxX64 | Self::LinuxArm64)
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|target| target.file_suffix() == name)
    }
}
