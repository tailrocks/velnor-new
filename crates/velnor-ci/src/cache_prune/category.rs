// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

/// Bytes a prune removed, by what they were.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Dependencies,
    Fingerprints,
    BuildScripts,
    Executables,
    Documentation,
    Scratch,
}

impl Category {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dependencies => "unused or workspace artifacts",
            Self::Fingerprints => "fingerprints",
            Self::BuildScripts => "build script outputs",
            Self::Executables => "executables and workspace outputs",
            Self::Documentation => "documentation",
            Self::Scratch => "nextest and temporary files",
        }
    }
}
