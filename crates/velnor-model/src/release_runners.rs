// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReleaseRunners {
    #[default]
    Ubuntu2604,
    BelowHelperGate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerArch {
    X64,
    Arm64,
}

pub(crate) const LEGACY_HOSTED_LABELS: [&str; 5] = [
    "ubuntu-latest",
    "ubuntu-24.04",
    "ubuntu-24.04-arm",
    "ubuntu-22.04",
    "ubuntu-22.04-arm",
];

impl ReleaseRunners {
    #[must_use]
    pub const fn hosted(self) -> &'static str {
        match self {
            Self::Ubuntu2604 => "ubuntu-26.04",
            Self::BelowHelperGate => "ubuntu-latest",
        }
    }

    #[must_use]
    pub const fn build(self, arch: RunnerArch) -> &'static str {
        match (self, arch) {
            (Self::Ubuntu2604, RunnerArch::X64) => "ubuntu-26.04",
            (Self::Ubuntu2604, RunnerArch::Arm64) => "ubuntu-26.04-arm",
            (Self::BelowHelperGate, RunnerArch::X64) => "ubuntu-24.04",
            (Self::BelowHelperGate, RunnerArch::Arm64) => "ubuntu-24.04-arm",
        }
    }

    #[must_use]
    pub const fn fallback(self, arch: RunnerArch) -> &'static str {
        match arch {
            RunnerArch::X64 => self.hosted(),
            RunnerArch::Arm64 => self.build(RunnerArch::Arm64),
        }
    }
}
