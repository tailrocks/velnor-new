// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::homebrew::Version;

const FULL_COMMIT_LEN: usize = 40;
const SHORT_COMMIT_LEN: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PreviewVersion {
    base: Version,
    count: u64,
    commit: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewVersionError {
    text: String,
}

impl fmt::Display for PreviewVersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "preview version {:?} must look like 1.2.3-preview.45+abcdef0",
            self.text
        )
    }
}

impl std::error::Error for PreviewVersionError {}

impl PreviewVersion {
    pub fn new(base: Version, count: u64, full_commit: &str) -> Result<Self, PreviewVersionError> {
        if count == 0 || !is_lower_hex(full_commit, FULL_COMMIT_LEN) {
            return Err(PreviewVersionError {
                text: format!("{base}-preview.{count}+{full_commit}"),
            });
        }
        Ok(Self {
            base,
            count,
            commit: full_commit[..SHORT_COMMIT_LEN].to_owned(),
        })
    }

    pub fn parse(text: &str) -> Result<Self, PreviewVersionError> {
        let err = || PreviewVersionError {
            text: text.to_owned(),
        };
        let (version_part, rest) = text.split_once("-preview.").ok_or_else(err)?;
        let base = Version::parse(version_part).ok_or_else(err)?;
        let (count_part, commit_part) = rest.split_once('+').ok_or_else(err)?;
        let count = parse_positive_u64(count_part).ok_or_else(err)?;
        if !is_lower_hex(commit_part, SHORT_COMMIT_LEN) {
            return Err(err());
        }
        Ok(Self {
            base,
            count,
            commit: commit_part.to_owned(),
        })
    }

    #[must_use]
    pub fn base(&self) -> &Version {
        &self.base
    }

    #[must_use]
    pub fn count(&self) -> u64 {
        self.count
    }

    #[must_use]
    pub fn order_key(&self) -> (&Version, u64) {
        (&self.base, self.count)
    }

    #[must_use]
    pub fn is_of(&self, full_commit: &str) -> bool {
        is_lower_hex(full_commit, FULL_COMMIT_LEN) && full_commit.starts_with(&self.commit)
    }

    #[must_use]
    pub fn short_commit(&self) -> String {
        self.commit.clone()
    }
}

impl fmt::Display for PreviewVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-preview.{}+{}", self.base, self.count, self.commit)
    }
}

fn parse_positive_u64(text: &str) -> Option<u64> {
    let valid = text
        .as_bytes()
        .first()
        .is_some_and(|first| matches!(first, b'1'..=b'9'))
        && text.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| text.parse().ok()).flatten()
}

fn is_lower_hex(text: &str, len: usize) -> bool {
    text.len() == len
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}
