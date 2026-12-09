// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::runner_refusal::{RUNNER_ARM64, RUNNER_X64};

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

impl RunnerArch {
    #[must_use]
    pub const fn runner(self) -> &'static str {
        match self {
            Self::X64 => RUNNER_X64,
            Self::Arm64 => RUNNER_ARM64,
        }
    }
}
