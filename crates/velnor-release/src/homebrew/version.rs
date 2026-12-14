// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;
use std::fmt;

use super::{HomebrewError, HomebrewTarget, TagForm, VERSION_PLACEHOLDER};
use crate::PreviewVersion;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let version = Self {
            major: component(parts.next()?)?,
            minor: component(parts.next()?)?,
            patch: component(parts.next()?)?,
        };
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormulaVersion {
    Stable(Version),
    Preview(PreviewVersion),
}

impl fmt::Display for FormulaVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stable(version) => fmt::Display::fmt(version, f),
            Self::Preview(version) => fmt::Display::fmt(version, f),
        }
    }
}

pub fn compare_formula_versions<T: HomebrewTarget + ?Sized>(
    target: &T,
    existing: &FormulaVersion,
    requested: &FormulaVersion,
) -> Result<Ordering, HomebrewError> {
    match (existing, requested) {
        (FormulaVersion::Stable(current), FormulaVersion::Stable(candidate)) => {
            Ok(current.cmp(candidate))
        }
        (FormulaVersion::Preview(current), FormulaVersion::Preview(candidate)) => {
            Ok(current.order_key().cmp(&candidate.order_key()))
        }
        _ => Err(HomebrewError::ChannelChanged {
            kind: target.target_kind(),
            formula: target.name().to_string(),
        }),
    }
}

fn component(text: &str) -> Option<u64> {
    let plain = !text.is_empty()
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    plain.then(|| text.parse().ok()).flatten()
}

impl TagForm {
    #[must_use]
    pub fn version_of(&self, tag: &str) -> Option<Version> {
        match self {
            Self::V => Version::parse(tag.strip_prefix('v')?),
            Self::Bare => Version::parse(tag),
            Self::Prefixed { prefix } => {
                Version::parse(tag.strip_prefix(prefix.as_str())?.strip_prefix('v')?)
            }
            Self::Preview => None,
        }
    }
}

#[must_use]
pub fn expand_asset_template(template: &str, version: &Version) -> String {
    template.replace(VERSION_PLACEHOLDER, &version.to_string())
}

#[must_use]
pub fn looks_like_date_version(name: &str) -> bool {
    let bytes = name.as_bytes();
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let dash = |at: usize| bytes.get(at) == Some(&b'-');
    (0..bytes.len()).any(|start| {
        let dashed = (0..4).all(|offset| digit(start + offset))
            && dash(start + 4)
            && digit(start + 5)
            && digit(start + 6)
            && dash(start + 7)
            && digit(start + 8)
            && digit(start + 9);
        dashed || (0..8).all(|offset| digit(start + offset))
    })
}
