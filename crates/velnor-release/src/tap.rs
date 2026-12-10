// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

const TAP_PREFIX: &str = "homebrew-";
const FOREIGN_PREFIXES: [&str; 2] = ["homebrew-", "linuxbrew-"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrewPath {
    pub tap: String,
    pub directory: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapRepo {
    owner: String,
    name: String,
}

impl TapRepo {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (owner, name) = text.split_once('/')?;
        let suffix = name.strip_prefix(TAP_PREFIX)?;
        let owner_valid = !owner.is_empty()
            && owner
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let lowered = suffix.to_ascii_lowercase();
        let suffix_valid = !matches!(suffix, "" | "." | "..")
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
            && !FOREIGN_PREFIXES
                .iter()
                .any(|prefix| lowered.starts_with(prefix));
        (owner_valid && suffix_valid).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }

    #[must_use]
    pub fn owner(&self) -> &str {
        &self.owner
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn brew_path(&self) -> BrewPath {
        let short = self.name.strip_prefix(TAP_PREFIX).unwrap_or(&self.name);
        BrewPath {
            tap: format!("{}/{short}", self.owner).to_ascii_lowercase(),
            directory: format!("{}/{}", self.owner, self.name).to_ascii_lowercase(),
        }
    }

    #[must_use]
    pub fn install_name(&self, formula: &str) -> String {
        let short = self.name.strip_prefix(TAP_PREFIX).unwrap_or(&self.name);
        format!("{}/{short}/{formula}", self.owner)
    }
}

impl fmt::Display for TapRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}
