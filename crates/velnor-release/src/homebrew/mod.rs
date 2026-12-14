// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cask;
mod cask_config;
mod cask_existing;
mod config;
mod config_check;
mod conflicts;
mod error;
mod error_cask;
mod error_formula;
mod existing;
mod formula;
mod metadata;
mod version;

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

use crate::ReleaseTarget;

pub use cask::render_cask;
pub use cask_config::{AppBundle, CaskConfig, CaskMetadataSource, valid_cask_asset_template};
pub use cask_existing::parse_cask_release_urls;
pub use config::parse_config;
pub use error::{ContentProblem, HomebrewError, IdentityProblem, PlatformProblem};
pub use error_cask::CaskProblem;
pub use existing::{
    Decision, Existing, ExistingIdentity, ReleaseIdentity, decide, parse_release_urls,
};
pub use formula::{Archive, MAX_FORMULA_BYTES, ReleaseFacts, render_formula, ruby_string};
pub use metadata::{CaskMetadata, CrateMetadata, ManifestShape, inspect_manifest};
pub use version::{
    FormulaVersion, Version, compare_formula_versions, expand_asset_template,
    looks_like_date_version,
};

pub const PREVIEW_TAG_PREFIX: &str = "preview-";

const VERSION_PLACEHOLDER: &str = "{{ version }}";
const COMMIT_PLACEHOLDER: &str = "{{ commit }}";
const COMMIT_LENGTH: usize = 40;
const BOT_APP_MAX: usize = 34;
const FORMULA_NAME_MAX: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomebrewKind {
    Formula,
    Cask,
}

impl fmt::Display for HomebrewKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Formula => "formula",
            Self::Cask => "cask",
        })
    }
}

pub trait HomebrewTarget {
    fn target_kind(&self) -> HomebrewKind;
    fn name(&self) -> &FormulaName;
    fn channel(&self) -> Channel;
}

impl HomebrewTarget for FormulaConfig {
    fn target_kind(&self) -> HomebrewKind {
        HomebrewKind::Formula
    }

    fn name(&self) -> &FormulaName {
        &self.name
    }

    fn channel(&self) -> Channel {
        self.channel
    }
}

impl HomebrewTarget for CaskConfig {
    fn target_kind(&self) -> HomebrewKind {
        HomebrewKind::Cask
    }

    fn name(&self) -> &FormulaName {
        &self.name
    }

    fn channel(&self) -> Channel {
        self.channel
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomebrewConfig {
    pub bot_app: BotApp,
    pub formulas: Vec<FormulaConfig>,
    pub casks: Vec<CaskConfig>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaConfig {
    pub name: FormulaName,
    pub source: SourceRepo,
    pub signer: String,
    pub tag: TagForm,
    pub bin: String,
    pub manifest: String,
    pub depends_on: Vec<String>,
    pub conflicts_with: Vec<FormulaName>,
    pub linux_packages: Vec<String>,
    pub macos_deployment_target: String,
    pub channel: Channel,
    pub assets: BTreeMap<ReleaseTarget, String>,
    pub test: Option<FormulaTest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormulaTest {
    pub args: Vec<String>,
    pub expect: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Preview,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotApp(String);

impl BotApp {
    pub fn parse(text: &str) -> Result<Self, HomebrewError> {
        if text.len() <= BOT_APP_MAX && dashed_lowercase(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(HomebrewError::InvalidBotApp {
                value: text.to_owned(),
            })
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FormulaName(String);

impl FormulaName {
    pub fn parse(text: &str) -> Result<Self, HomebrewError> {
        let starts_with_letter = text
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_lowercase());
        if text.len() <= FORMULA_NAME_MAX && starts_with_letter && dashed_lowercase(text) {
            Ok(Self(text.to_owned()))
        } else {
            Err(HomebrewError::InvalidFormulaName {
                name: text.to_owned(),
            })
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FormulaName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRepo {
    pub owner: String,
    pub name: String,
}

impl SourceRepo {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (owner, name) = text.split_once('/')?;
        let owner_valid = !owner.is_empty()
            && !owner.starts_with('-')
            && !owner.ends_with('-')
            && owner
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let name_valid = !matches!(name, "" | "." | "..")
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        (owner_valid && name_valid).then(|| Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for SourceRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagForm {
    V,
    Bare,
    Prefixed { prefix: String },
    Preview,
}

impl TagForm {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let preview = format!("{PREVIEW_TAG_PREFIX}{COMMIT_PLACEHOLDER}");
        if text == preview {
            return Some(Self::Preview);
        }
        if text == VERSION_PLACEHOLDER {
            return Some(Self::Bare);
        }
        let prefix = text.strip_suffix(&format!("v{VERSION_PLACEHOLDER}"))?;
        if prefix.is_empty() {
            return Some(Self::V);
        }
        let stem = prefix.strip_suffix('-')?;
        dashed_lowercase(stem).then(|| Self::Prefixed {
            prefix: prefix.to_owned(),
        })
    }

    #[must_use]
    pub fn commit_of<'tag>(&self, tag: &'tag str) -> Option<&'tag str> {
        if !matches!(self, Self::Preview) {
            return None;
        }
        tag.strip_prefix(PREVIEW_TAG_PREFIX).filter(|commit| {
            commit.len() == COMMIT_LENGTH
                && commit
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
    }
}

#[must_use]
pub fn valid_asset_template(text: &str) -> bool {
    let expanded = text.replace(VERSION_PLACEHOLDER, "1.2.3");
    expanded.ends_with(".tar.gz")
        && !expanded.starts_with(['.', '-'])
        && expanded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn dashed_lowercase(text: &str) -> bool {
    text.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}
