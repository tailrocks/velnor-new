// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;
use velnor_model::ImageCredential;

use crate::error::ReleaseError;
use crate::error_family::FamilyError;
use crate::family::FamilyPlan;
use crate::family_options::FamilyTrigger;
use crate::homebrew::{FormulaName, TagForm, looks_like_date_version, valid_asset_template};
use crate::plan::BinaryPlan;
use crate::target::ReleaseTarget;
use crate::velnor_config::{BinaryFormat, refuse_expressions};

const TAP_PREFIX: &str = "homebrew-";
const FOREIGN_PREFIXES: [&str; 2] = ["homebrew-", "linuxbrew-"];
const MAX_FORMULAS: usize = 50;
const PREVIEW_FORMULA_SUFFIX: &str = "-preview";
const DEFAULT_APP_ID_SECRET: &str = "TAP_DISPATCH_APP_ID";
const DEFAULT_APP_KEY_SECRET: &str = "TAP_DISPATCH_APP_PRIVATE_KEY";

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

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TapConfig {
    pub(crate) repo: String,
    pub(crate) formulas: Option<Vec<String>>,
    pub(crate) casks: Option<Vec<String>>,
    pub(crate) app_id_secret: Option<String>,
    pub(crate) app_key_secret: Option<String>,
}

impl TapConfig {
    pub(crate) fn refuse_expressions(&self) -> Result<(), ReleaseError> {
        refuse_expressions("tap.repo", &[&self.repo])?;
        if let Some(formulas) = &self.formulas {
            let refs: Vec<&str> = formulas.iter().map(String::as_str).collect();
            refuse_expressions("tap.formulas", &refs)?;
        }
        if let Some(casks) = &self.casks {
            let refs: Vec<&str> = casks.iter().map(String::as_str).collect();
            refuse_expressions("tap.casks", &refs)?;
        }
        if let Some(secret) = &self.app_id_secret {
            refuse_expressions("tap.app_id_secret", &[secret])?;
        }
        if let Some(secret) = &self.app_key_secret {
            refuse_expressions("tap.app_key_secret", &[secret])?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TapPlan {
    pub repo: TapRepo,
    pub formulas: Vec<FormulaName>,
    pub casks: Vec<FormulaName>,
    pub app_id_secret: String,
    pub app_key_secret: String,
}

fn derive_preview_names(
    names: &[FormulaName],
    on_invalid: impl Fn(&str) -> TapError,
    on_collision: impl Fn(&str, &str) -> TapError,
) -> Result<Vec<FormulaName>, TapError> {
    let mut previews = Vec::with_capacity(names.len());
    for entry in names {
        let candidate = format!("{}{PREVIEW_FORMULA_SUFFIX}", entry.as_str());
        let preview = FormulaName::parse(&candidate).map_err(|_| on_invalid(entry.as_str()))?;
        if names.contains(&preview) {
            return Err(on_collision(entry.as_str(), preview.as_str()));
        }
        previews.push(preview);
    }
    Ok(previews)
}

impl TapPlan {
    pub fn preview_formulas(&self) -> Result<Vec<FormulaName>, TapError> {
        derive_preview_names(
            &self.formulas,
            |formula| TapError::PreviewFormulaName {
                formula: formula.to_owned(),
            },
            |formula, preview| TapError::PreviewFormulaCollision {
                formula: formula.to_owned(),
                preview: preview.to_owned(),
            },
        )
    }

    pub fn preview_casks(&self) -> Result<Vec<FormulaName>, TapError> {
        derive_preview_names(
            &self.casks,
            |cask| TapError::PreviewCaskName {
                cask: cask.to_owned(),
            },
            |cask, preview| TapError::PreviewCaskCollision {
                cask: cask.to_owned(),
                preview: preview.to_owned(),
            },
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TapError {
    InvalidRepo { value: String },
    EmptyFormulas,
    EmptyCasks,
    UnknownFormula { value: String },
    AmbiguousFormula { value: String },
    DuplicateFormula { value: String },
    DuplicateCask { value: String },
    TooManyFormulas { count: usize },
    TooManyCasks { count: usize },
    InvalidFormulaName { value: String },
    InvalidCaskName { value: String },
    PreviewFormulaName { formula: String },
    PreviewFormulaCollision { formula: String, preview: String },
    PreviewCaskName { cask: String },
    PreviewCaskCollision { cask: String, preview: String },
    NeedsArchiveFormat { value: String },
    NeedsLinuxX64 { value: String },
    InvalidAssetName { value: String, asset: String },
    InvalidSecretName { key: &'static str, value: String },
    SecretsMatch,
    NeedsAttest,
    NeedsTagPush,
    InvalidFamilyTag { value: String },
}

#[must_use]
pub fn valid_linux_x64_archive(asset: &str, tag_form: &TagForm) -> bool {
    valid_asset_template(asset)
        && (!matches!(tag_form, TagForm::V | TagForm::Bare) || !looks_like_date_version(asset))
}

pub(crate) fn plan_tap(
    config: Option<&TapConfig>,
    family: Option<&FamilyPlan>,
    binaries: &[BinaryPlan],
) -> Result<Option<TapPlan>, ReleaseError> {
    let Some(config) = config else {
        return Ok(None);
    };
    let Some(family) = family else {
        return Err(FamilyError::NeedsFamilyTag { key: "tap" }.into());
    };
    let repo = TapRepo::parse(&config.repo).ok_or_else(|| TapError::InvalidRepo {
        value: config.repo.clone(),
    })?;
    let tag_form = family_for_tap(family)?;
    let formulas = if config.formulas.is_none() && config.casks.is_some() {
        Vec::new()
    } else {
        select_formulas(config, binaries, &tag_form)?
    };
    let casks = match &config.casks {
        Some(list) => select_casks(list)?,
        None => Vec::new(),
    };
    let app_id_secret = secret_name(
        "app_id_secret",
        config.app_id_secret.as_deref(),
        DEFAULT_APP_ID_SECRET,
    )?;
    let app_key_secret = secret_name(
        "app_key_secret",
        config.app_key_secret.as_deref(),
        DEFAULT_APP_KEY_SECRET,
    )?;
    if app_id_secret == app_key_secret {
        return Err(TapError::SecretsMatch.into());
    }
    Ok(Some(TapPlan {
        repo,
        formulas,
        casks,
        app_id_secret,
        app_key_secret,
    }))
}

fn select_casks(list: &[String]) -> Result<Vec<FormulaName>, TapError> {
    if list.is_empty() {
        return Err(TapError::EmptyCasks);
    }
    if list.len() > MAX_FORMULAS {
        return Err(TapError::TooManyCasks { count: list.len() });
    }
    let mut seen = BTreeSet::new();
    let mut casks = Vec::with_capacity(list.len());
    for raw_name in list {
        let cask = FormulaName::parse(raw_name).map_err(|_| TapError::InvalidCaskName {
            value: raw_name.to_owned(),
        })?;
        if !seen.insert(raw_name.as_str()) {
            return Err(TapError::DuplicateCask {
                value: raw_name.to_owned(),
            });
        }
        casks.push(cask);
    }
    Ok(casks)
}

fn family_for_tap(family: &FamilyPlan) -> Result<TagForm, TapError> {
    if !family.attest {
        return Err(TapError::NeedsAttest);
    }
    if family.trigger != FamilyTrigger::TagPush {
        return Err(TapError::NeedsTagPush);
    }
    match TagForm::parse(family.tag_pattern.as_str()) {
        Some(form @ (TagForm::V | TagForm::Bare | TagForm::Prefixed { .. })) => Ok(form),
        _ => Err(TapError::InvalidFamilyTag {
            value: family.tag_pattern.as_str().to_owned(),
        }),
    }
}

fn select_formulas(
    config: &TapConfig,
    binaries: &[BinaryPlan],
    tag_form: &TagForm,
) -> Result<Vec<FormulaName>, TapError> {
    let explicit = config.formulas.is_some();
    let names: Vec<&str> = match &config.formulas {
        Some(list) => {
            if list.is_empty() {
                return Err(TapError::EmptyFormulas);
            }
            list.iter().map(String::as_str).collect()
        }
        None => binaries.iter().map(|binary| binary.bin.as_str()).collect(),
    };
    let mut seen = BTreeSet::new();
    let mut selected = Vec::new();
    for raw_name in names {
        let formula = FormulaName::parse(raw_name).map_err(|_| TapError::InvalidFormulaName {
            value: raw_name.to_owned(),
        })?;
        if explicit && !seen.insert(raw_name) {
            return Err(TapError::DuplicateFormula {
                value: raw_name.to_owned(),
            });
        }
        let binary = match_binary(binaries, raw_name)?;
        selected.push((formula, binary));
    }
    if selected.len() > MAX_FORMULAS {
        return Err(TapError::TooManyFormulas {
            count: selected.len(),
        });
    }
    let mut formulas = Vec::with_capacity(selected.len());
    for (formula, binary) in selected {
        check_binary(formula.as_str(), binary, tag_form)?;
        formulas.push(formula);
    }
    Ok(formulas)
}

fn match_binary<'a>(binaries: &'a [BinaryPlan], name: &str) -> Result<&'a BinaryPlan, TapError> {
    let mut matches = binaries.iter().filter(|binary| binary.bin == name);
    let Some(binary) = matches.next() else {
        return Err(TapError::UnknownFormula {
            value: name.to_owned(),
        });
    };
    if matches.next().is_some() {
        return Err(TapError::AmbiguousFormula {
            value: name.to_owned(),
        });
    }
    Ok(binary)
}

fn check_binary(name: &str, binary: &BinaryPlan, tag_form: &TagForm) -> Result<(), TapError> {
    if binary.format != BinaryFormat::Archive {
        return Err(TapError::NeedsArchiveFormat {
            value: name.to_owned(),
        });
    }
    if !binary.platforms.contains(&ReleaseTarget::LinuxX64)
        || binary.optional_platforms.contains(&ReleaseTarget::LinuxX64)
    {
        return Err(TapError::NeedsLinuxX64 {
            value: name.to_owned(),
        });
    }
    let asset = binary.archive_asset_template(ReleaseTarget::LinuxX64);
    if !valid_linux_x64_archive(&asset, tag_form) {
        return Err(TapError::InvalidAssetName {
            value: name.to_owned(),
            asset,
        });
    }
    Ok(())
}

fn secret_name(key: &'static str, value: Option<&str>, default: &str) -> Result<String, TapError> {
    let resolved = value.unwrap_or(default);
    if !valid_secret_name(resolved) || ImageCredential::reserved_for_pull_login(resolved) {
        return Err(TapError::InvalidSecretName {
            key,
            value: resolved.to_owned(),
        });
    }
    Ok(resolved.to_owned())
}

fn valid_secret_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_uppercase() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        && !name.starts_with("GITHUB_")
}

impl TapRepo {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (owner, name) = text.split_once('/')?;
        let suffix = name.strip_prefix(TAP_PREFIX)?;
        let owner_valid = !owner.is_empty()
            && !owner.starts_with('-')
            && !owner.ends_with('-')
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
