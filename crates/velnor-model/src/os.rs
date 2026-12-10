// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::ids::RunnerLabel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "linux" => Some(Self::Linux),
            "macos" => Some(Self::Macos),
            "windows" => Some(Self::Windows),
            _ => None,
        }
    }

    #[must_use]
    pub fn of_label(label: &RunnerLabel) -> Option<Self> {
        let label = label.as_str().to_ascii_lowercase();
        if label.starts_with("ubuntu-") {
            Some(Self::Linux)
        } else if label.starts_with("macos-") || label == "velnor-mac" {
            Some(Self::Macos)
        } else if label.starts_with("windows-") {
            Some(Self::Windows)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

impl fmt::Display for Os {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
