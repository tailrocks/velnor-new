// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::ids::RepoPath;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Weakening {
    pub file: RepoPath,
    pub setting: String,
    pub effect: String,
    pub inherited_checked_profile_policy: bool,
}

impl fmt::Display for Weakening {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.file, self.setting, self.effect)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    Missing,
    Invalid(String),
    Git(String),
    Inherited(String),
    Outside(String),
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("its manifest is not in the checkout"),
            Self::Invalid(detail) => write!(f, "its manifest does not parse: {detail}"),
            Self::Git(key) => write!(f, "it has the git dependency {key}"),
            Self::Inherited(key) => {
                write!(
                    f,
                    "its workspace does not say where the dependency {key} is"
                )
            }
            Self::Outside(key) => write!(f, "its dependency {key} is outside the repository"),
        }
    }
}
