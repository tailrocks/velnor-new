// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use super::config::{no_expression, parse_tag_form, valid_manifest, valid_signer};
use super::config_check::deployment_target_of;
use super::conflicts::parse_cask_conflicts;
use super::error_cask::CaskProblem;
use super::{
    Channel, FormulaName, HomebrewError, IdentityProblem, PlatformProblem, SourceRepo, TagForm,
    VERSION_PLACEHOLDER,
};
use crate::{MacosRelease, ReleaseTarget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppBundle(String);

impl AppBundle {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let stem = text.strip_suffix(".app")?;
        let valid = !stem.is_empty()
            && !stem.starts_with(' ')
            && !stem.ends_with(' ')
            && !stem.contains("  ")
            && !text.starts_with(['-', '.'])
            && !text.contains("..")
            && !text.contains("#{")
            && !text.chars().any(|ch| {
                ch.is_control()
                    || (ch.is_whitespace() && ch != ' ')
                    || matches!(ch, '/' | '\\' | '"' | '\'')
            });
        valid.then(|| Self(text.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaskMetadataSource {
    Manifest(String),
    Explicit { desc: String, homepage: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaskConfig {
    pub name: FormulaName,
    pub source: SourceRepo,
    pub signer: String,
    pub tag: TagForm,
    pub channel: Channel,
    pub app: AppBundle,
    pub display_name: String,
    pub metadata: CaskMetadataSource,
    pub macos_deployment_target: String,
    pub conflicts_with: Vec<FormulaName>,
    pub caveats: Option<String>,
    pub assets: BTreeMap<ReleaseTarget, String>,
}

impl CaskConfig {
    #[must_use]
    pub fn audit_os(&self) -> MacosRelease {
        MacosRelease::of_target(&self.macos_deployment_target).unwrap_or(MacosRelease::NEWEST)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawCask {
    pub(super) name: String,
    source: String,
    signer: String,
    tag: String,
    #[serde(default)]
    channel: Channel,
    app: String,
    display_name: Option<String>,
    manifest: Option<String>,
    desc: Option<String>,
    homepage: Option<String>,
    macos_deployment_target: Option<String>,
    #[serde(default)]
    conflicts_with: Vec<String>,
    caveats: Option<String>,
    platforms: BTreeMap<String, String>,
}

#[must_use]
pub fn valid_cask_asset_template(text: &str) -> bool {
    let expanded = text.replace(VERSION_PLACEHOLDER, "1.2.3");
    let stem = expanded
        .strip_suffix(".zip")
        .or_else(|| expanded.strip_suffix(".dmg"));
    stem.is_some_and(|stem| !stem.is_empty())
        && !expanded.starts_with(['.', '-'])
        && !expanded.contains("..")
        && expanded
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

pub(super) fn parse_cask(raw: RawCask) -> Result<CaskConfig, HomebrewError> {
    let name = FormulaName::parse(&raw.name)?;
    let cask = name.as_str();
    refuse_cask_expressions(&raw)?;
    let source = SourceRepo::parse(&raw.source).ok_or_else(|| {
        HomebrewError::cask_identity(
            cask,
            IdentityProblem::Source {
                value: raw.source.clone(),
            },
        )
    })?;
    if !valid_signer(&raw.signer) {
        return Err(HomebrewError::cask_identity(
            cask,
            IdentityProblem::Signer { value: raw.signer },
        ));
    }
    let tag = parse_tag_form(&raw.tag, raw.channel)
        .map_err(|problem| HomebrewError::cask_identity(cask, problem))?;
    let app = AppBundle::parse(&raw.app).ok_or_else(|| {
        HomebrewError::cask(
            cask,
            CaskProblem::InvalidApp {
                value: raw.app.clone(),
            },
        )
    })?;
    let display_name = parse_display_name(cask, raw.display_name)?;
    let metadata = parse_metadata(cask, raw.manifest, raw.desc, raw.homepage)?;
    let assets = cask_assets(cask, raw.channel, &raw.platforms)?;
    let macos_deployment_target = deployment_target_of(raw.macos_deployment_target, &assets)
        .map_err(|problem| HomebrewError::cask(cask, platform_to_cask(problem)))?;
    let conflicts_with = parse_cask_conflicts(&name, raw.conflicts_with)?;
    let caveats = parse_caveats(cask, raw.caveats)?;
    Ok(CaskConfig {
        name,
        source,
        signer: raw.signer,
        tag,
        channel: raw.channel,
        app,
        display_name,
        metadata,
        macos_deployment_target,
        conflicts_with,
        caveats,
        assets,
    })
}

fn refuse_cask_expressions(raw: &RawCask) -> Result<(), HomebrewError> {
    let values = [
        ("source", &raw.source),
        ("signer", &raw.signer),
        ("tag", &raw.tag),
        ("app", &raw.app),
    ]
    .into_iter()
    .chain(raw.display_name.as_ref().map(|v| ("display_name", v)))
    .chain(raw.manifest.as_ref().map(|v| ("manifest", v)))
    .chain(raw.desc.as_ref().map(|v| ("desc", v)))
    .chain(raw.homepage.as_ref().map(|v| ("homepage", v)))
    .chain(
        raw.macos_deployment_target
            .as_ref()
            .map(|v| ("macos_deployment_target", v)),
    )
    .chain(raw.conflicts_with.iter().map(|v| ("conflicts_with", v)))
    .chain(raw.caveats.as_ref().map(|v| ("caveats", v)))
    .chain(raw.platforms.keys().map(|k| ("platforms", k)))
    .chain(raw.platforms.values().map(|v| ("platforms", v)));
    for (key, value) in values {
        no_expression(key, &[value])?;
    }
    Ok(())
}

fn parse_display_name(cask: &str, value: Option<String>) -> Result<String, HomebrewError> {
    let Some(value) = value else {
        return Ok(cask.to_owned());
    };
    if value.trim().is_empty() || value.chars().any(char::is_control) {
        return Err(HomebrewError::cask(cask, CaskProblem::InvalidDisplayName));
    }
    Ok(value)
}

fn parse_metadata(
    cask: &str,
    manifest: Option<String>,
    desc: Option<String>,
    homepage: Option<String>,
) -> Result<CaskMetadataSource, HomebrewError> {
    match (manifest, desc, homepage) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => Err(HomebrewError::cask(
            cask,
            CaskProblem::ConflictingMetadataSources,
        )),
        (None, Some(_), None) | (None, None, Some(_)) => Err(HomebrewError::cask(
            cask,
            CaskProblem::PartialExplicitMetadata,
        )),
        (None, Some(desc), Some(homepage)) => {
            check_explicit(cask, "desc", &desc)?;
            check_explicit(cask, "homepage", &homepage)?;
            Ok(CaskMetadataSource::Explicit { desc, homepage })
        }
        (manifest, None, None) => {
            let path = manifest.unwrap_or_else(|| "Cargo.toml".to_owned());
            if !valid_manifest(&path) {
                return Err(HomebrewError::cask(
                    cask,
                    CaskProblem::InvalidManifest { path },
                ));
            }
            Ok(CaskMetadataSource::Manifest(path))
        }
    }
}

fn check_explicit(cask: &str, field: &'static str, value: &str) -> Result<(), HomebrewError> {
    if value.trim().is_empty() {
        return Err(HomebrewError::cask(
            cask,
            CaskProblem::EmptyExplicitField { field },
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(HomebrewError::cask(
            cask,
            CaskProblem::ControlCharacter { field },
        ));
    }
    Ok(())
}

fn cask_assets(
    cask: &str,
    channel: Channel,
    platforms: &BTreeMap<String, String>,
) -> Result<BTreeMap<ReleaseTarget, String>, HomebrewError> {
    if platforms.is_empty() {
        return Err(HomebrewError::cask(cask, CaskProblem::NoneNamed));
    }
    let mut assets = BTreeMap::new();
    for (platform, asset) in platforms {
        let target = ReleaseTarget::parse(platform).ok_or_else(|| {
            HomebrewError::cask(
                cask,
                CaskProblem::UnknownPlatform {
                    platform: platform.clone(),
                },
            )
        })?;
        if target.is_linux() {
            return Err(HomebrewError::cask(
                cask,
                CaskProblem::UnsupportedPlatform {
                    platform: platform.clone(),
                },
            ));
        }
        assets.insert(target, asset.clone());
    }
    if !assets.keys().any(|target| target.is_macos()) {
        return Err(HomebrewError::cask(cask, CaskProblem::NeedsMacosPlatform));
    }
    let mut templates = BTreeSet::new();
    for (target, asset) in &assets {
        if !valid_cask_asset_template(asset) {
            return Err(HomebrewError::cask(
                cask,
                CaskProblem::InvalidAsset {
                    platform: target.file_suffix().to_owned(),
                    asset: asset.clone(),
                },
            ));
        }
        if channel == Channel::Preview && asset.contains(VERSION_PLACEHOLDER) {
            return Err(HomebrewError::cask(
                cask,
                CaskProblem::PreviewVersionAsset {
                    platform: target.file_suffix().to_owned(),
                    asset: asset.clone(),
                },
            ));
        }
        if !templates.insert(asset.as_str()) {
            return Err(HomebrewError::cask(
                cask,
                CaskProblem::DuplicateAsset {
                    asset: asset.clone(),
                },
            ));
        }
    }
    Ok(assets)
}

fn parse_caveats(cask: &str, caveats: Option<String>) -> Result<Option<String>, HomebrewError> {
    let Some(text) = caveats else {
        return Ok(None);
    };
    let bad_char = text.chars().any(|ch| ch.is_control() && ch != '\n');
    let bad_line = text
        .lines()
        .any(|line| matches!(line.trim(), "EOS" | "'EOS'"));
    if text.trim().is_empty() || bad_char || bad_line {
        return Err(HomebrewError::cask(cask, CaskProblem::InvalidCaveats));
    }
    Ok(Some(text))
}

fn platform_to_cask(problem: PlatformProblem) -> CaskProblem {
    match problem {
        PlatformProblem::InvalidDeploymentTarget { value } => {
            CaskProblem::InvalidDeploymentTarget { value }
        }
        PlatformProblem::DeploymentTargetBelowMinimum { value, minimum } => {
            CaskProblem::DeploymentTargetBelowMinimum { value, minimum }
        }
        PlatformProblem::DeploymentTargetNeedsMacos | PlatformProblem::MissingLinuxX64 => {
            CaskProblem::NeedsMacosPlatform
        }
        PlatformProblem::Unknown { platform } => CaskProblem::UnknownPlatform { platform },
        PlatformProblem::NoneNamed => CaskProblem::NoneNamed,
        PlatformProblem::InvalidAsset { platform, asset } => {
            CaskProblem::InvalidAsset { platform, asset }
        }
        PlatformProblem::PreviewVersionAsset { platform, asset } => {
            CaskProblem::PreviewVersionAsset { platform, asset }
        }
        PlatformProblem::DuplicateAsset { asset } => CaskProblem::DuplicateAsset { asset },
    }
}
