// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::asset_name::asset_name_uses_version;
use crate::error::ReleaseError;
use crate::error_family::FamilyError;
use crate::family::FamilyPlan;
use crate::homebrew::FormulaName;
use crate::plan::BinaryPlan;
use crate::velnor_config::{BinaryFormat, VelnorConfig};

pub const DEFAULT_PREVIEW_KEEP: u8 = 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPreview {
    keep: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewPlan {
    pub keep: u8,
    pub tap_formulas: Vec<FormulaName>,
    pub tap_casks: Vec<FormulaName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    NeedsAttest,
    Keep { value: i64 },
    BinaryKey { package: String, what: &'static str },
    ChecksumsFile,
    Checks,
}

pub(crate) fn parse_optional_preview(
    raw: Option<RawPreview>,
    has_family_tag: bool,
) -> Result<Option<PreviewPlan>, ReleaseError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if !has_family_tag {
        return Err(FamilyError::NeedsFamilyTag { key: "preview" }.into());
    }
    let value = raw.keep.unwrap_or(i64::from(DEFAULT_PREVIEW_KEEP));
    let keep = u8::try_from(value)
        .ok()
        .filter(|keep| (1..=100).contains(keep))
        .ok_or(PreviewError::Keep { value })?;
    Ok(Some(PreviewPlan {
        keep,
        tap_formulas: Vec::new(),
        tap_casks: Vec::new(),
    }))
}

pub(crate) fn check_preview(
    config: &VelnorConfig,
    family: Option<&FamilyPlan>,
    binaries: &[BinaryPlan],
) -> Result<(), ReleaseError> {
    if config.preview.is_none() {
        return Ok(());
    }
    let Some(family) = family else {
        return Err(FamilyError::NeedsFamilyTag { key: "preview" }.into());
    };
    if !family.attest {
        return Err(PreviewError::NeedsAttest.into());
    }
    if family.checksums_file.is_some() {
        return Err(PreviewError::ChecksumsFile.into());
    }
    if !config.checks.is_empty() {
        return Err(PreviewError::Checks.into());
    }
    for binary in binaries {
        let what = if binary.format == BinaryFormat::Raw {
            Some("format = \"raw\"")
        } else if binary
            .asset_name
            .as_deref()
            .is_some_and(asset_name_uses_version)
        {
            Some("an asset_name that holds {{ version }}")
        } else if binary.smoke {
            Some("smoke = true")
        } else if !binary.optional_platforms.is_empty() {
            Some("optional_platforms")
        } else {
            None
        };
        if let Some(what) = what {
            return Err(PreviewError::BinaryKey {
                package: binary.package.clone(),
                what,
            }
            .into());
        }
    }
    Ok(())
}
