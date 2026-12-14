// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};
use velnor_release::{Channel, TagForm};

use super::Verified;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DetectRow {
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
            formula: verified.formula.name.to_string(),
            asset: url.rsplit('/').next().unwrap_or_default().to_owned(),
            url: url.to_owned(),
            tag: tag.clone(),
            expected: verified.version.to_string(),
        })
        .collect()
}
