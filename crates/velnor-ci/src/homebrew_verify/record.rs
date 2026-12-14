// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};
use velnor_release::homebrew::{FormulaVersion, expand_asset_template};
use velnor_release::{Channel, TagForm};

use super::{Verified, VerifiedCask};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetectKind {
    #[default]
    Formula,
    Cask,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectRow {
    #[serde(default)]
    pub kind: DetectKind,
    pub formula: String,
    pub asset: String,
    pub url: String,
    pub tag: Option<String>,
    pub expected: String,
}

#[must_use]
pub fn detect_rows(verified: &Verified<'_>) -> Vec<DetectRow> {
    if verified.formula.channel != Channel::Stable {
        return Vec::new();
    }
    let tag = matches!(verified.formula.tag, TagForm::Prefixed { .. })
        .then(|| verified.version.to_string());
    verified
        .text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("url \""))
        .filter_map(|rest| rest.split_once('"').map(|(url, _)| url))
        .map(|url| DetectRow {
            kind: DetectKind::Formula,
            formula: verified.formula.name.to_string(),
            asset: url.rsplit('/').next().unwrap_or_default().to_owned(),
            url: url.to_owned(),
            tag: tag.clone(),
            expected: verified.version.to_string(),
        })
        .collect()
}

#[must_use]
pub fn detect_cask_rows(verified: &VerifiedCask<'_>) -> Vec<DetectRow> {
    if verified.cask.channel != Channel::Stable {
        return Vec::new();
    }
    let FormulaVersion::Stable(stable_version) = &verified.version else {
        return Vec::new();
    };
    let expected = stable_version.to_string();
    let tag = matches!(verified.cask.tag, TagForm::Prefixed { .. }).then(|| expected.clone());
    verified
        .cask
        .assets
        .values()
        .map(|template| {
            let asset = expand_asset_template(template, stable_version);
            let url = format!(
                "https://github.com/{}/releases/download/{}/{asset}",
                verified.cask.source, verified.tag
            );
            DetectRow {
                kind: DetectKind::Cask,
                formula: verified.cask.name.to_string(),
                asset,
                url,
                tag: tag.clone(),
                expected: expected.clone(),
            }
        })
        .collect()
}
