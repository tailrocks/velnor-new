// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::cask_config::{RawCask, parse_cask};
use super::config_check::{deployment_target, formula_test};
use super::conflicts::{check_cask_reciprocity, check_reciprocity, parse_formula_conflicts};
use super::{
    BotApp, Channel, ContentProblem, FormulaConfig, FormulaName, HomebrewConfig, HomebrewError,
    IdentityProblem, PlatformProblem, SourceRepo, TagForm, VERSION_PLACEHOLDER,
    valid_asset_template,
};
use crate::ReleaseError;
use crate::ReleaseTarget;
use crate::bundle::safe_path;
use crate::release_plz::valid_package_name;
use crate::velnor_config::refuse_expressions;

const MAX_LINUX_PACKAGES: usize = 32;
const WORKFLOWS_DIRECTORY: &str = ".github/workflows/";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    schema: i64,
    #[serde(default)]
    bot_app: String,
    #[serde(default)]
    formula: Vec<RawFormula>,
    #[serde(default)]
    cask: Vec<RawCask>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFormula {
    name: String,
    source: String,
    signer: String,
    tag: String,
    bin: Option<String>,
    manifest: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    #[serde(default)]
    conflicts_with: Vec<String>,
    #[serde(default)]
    linux_packages: Vec<String>,
    macos_deployment_target: Option<String>,
    #[serde(default)]
    channel: Channel,
    platforms: BTreeMap<String, String>,
    test: Option<RawTest>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawTest {
    pub(super) args: Vec<String>,
    pub(super) expect: String,
}

pub fn parse_config(text: &str) -> Result<HomebrewConfig, HomebrewError> {
    let raw = toml::from_str::<Raw>(text).map_err(|error| HomebrewError::InvalidToml {
        message: error.to_string(),
    })?;
    if raw.schema != 1 {
        return Err(HomebrewError::WrongSchema { found: raw.schema });
    }
    no_expression("bot_app", &[&raw.bot_app])?;
    let bot_app = BotApp::parse(&raw.bot_app)?;
    if raw.formula.is_empty() && raw.cask.is_empty() {
        return Err(HomebrewError::NoFormulas);
    }
    let mut seen_formulas = BTreeSet::new();
    let mut formulas = Vec::with_capacity(raw.formula.len());
    for formula in raw.formula {
        no_expression("name", &[&formula.name])?;
        let parsed = formula_config(formula)?;
        if !seen_formulas.insert(parsed.name.clone()) {
            return Err(HomebrewError::DuplicateFormula {
                name: parsed.name.to_string(),
            });
        }
        formulas.push(parsed);
    }
    check_reciprocity(&formulas)?;
    let mut seen_casks = BTreeSet::new();
    let mut casks = Vec::with_capacity(raw.cask.len());
    for cask in raw.cask {
        no_expression("name", &[&cask.name])?;
        let parsed = parse_cask(cask)?;
        if !seen_casks.insert(parsed.name.clone()) {
            return Err(HomebrewError::DuplicateCask {
                name: parsed.name.to_string(),
            });
        }
        casks.push(parsed);
    }
    check_cask_reciprocity(&casks, &formulas)?;
    Ok(HomebrewConfig {
        bot_app,
        formulas,
        casks,
    })
}

pub(super) fn no_expression(key: &str, values: &[&str]) -> Result<(), HomebrewError> {
    if let Err(ReleaseError::ExpressionInValue { key, value }) = refuse_expressions(key, values) {
        return Err(HomebrewError::ExpressionInValue { key, value });
    }
    Ok(())
}

fn formula_config(raw: RawFormula) -> Result<FormulaConfig, HomebrewError> {
    let name = FormulaName::parse(&raw.name)?;
    let formula = name.as_str();
    refuse_expressions_of(&raw)?;
    let source = SourceRepo::parse(&raw.source).ok_or_else(|| {
        HomebrewError::identity(
            formula,
            IdentityProblem::Source {
                value: raw.source.clone(),
            },
        )
    })?;
    if !valid_signer(&raw.signer) {
        return Err(HomebrewError::identity(
            formula,
            IdentityProblem::Signer { value: raw.signer },
        ));
    }
    let tag = tag_form(formula, &raw.tag, raw.channel)?;
    let assets = assets(formula, raw.channel, &raw.platforms)?;
    let linux_packages = linux_packages(formula, raw.linux_packages)?;
    let bin = raw.bin.unwrap_or_else(|| raw.name.clone());
    if !valid_package_name(&bin) {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::InvalidBin { bin },
        ));
    }
    let manifest = raw.manifest.unwrap_or_else(|| "Cargo.toml".to_owned());
    if !valid_manifest(&manifest) {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::InvalidManifest { path: manifest },
        ));
    }
    if let Some(dependency) = raw.depends_on.iter().find(|name| !valid_dependency(name)) {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::InvalidDependency {
                dependency: dependency.clone(),
            },
        ));
    }
    let conflicts_with = parse_formula_conflicts(&name, raw.conflicts_with)?;
    let test = raw
        .test
        .map(|test| formula_test(formula, test))
        .transpose()?;
    let macos_deployment_target = deployment_target(formula, raw.macos_deployment_target, &assets)?;
    Ok(FormulaConfig {
        name,
        source,
        signer: raw.signer,
        tag,
        bin,
        manifest,
        depends_on: raw.depends_on,
        conflicts_with,
        linux_packages,
        macos_deployment_target,
        channel: raw.channel,
        assets,
        test,
    })
}

fn refuse_expressions_of(raw: &RawFormula) -> Result<(), HomebrewError> {
    let values = [
        ("source", &raw.source),
        ("signer", &raw.signer),
        ("tag", &raw.tag),
    ]
    .into_iter()
    .chain(raw.bin.as_ref().map(|value| ("bin", value)))
    .chain(raw.manifest.as_ref().map(|value| ("manifest", value)))
    .chain(raw.depends_on.iter().map(|value| ("depends_on", value)))
    .chain(
        raw.conflicts_with
            .iter()
            .map(|value| ("conflicts_with", value)),
    )
    .chain(
        raw.linux_packages
            .iter()
            .map(|value| ("linux_packages", value)),
    )
    .chain(
        raw.macos_deployment_target
            .as_ref()
            .map(|value| ("macos_deployment_target", value)),
    )
    .chain(raw.platforms.values().map(|value| ("platforms", value)))
    .chain(
        raw.test
            .iter()
            .flat_map(|test| test.args.iter().map(|value| ("test.args", value))),
    )
    .chain(raw.test.iter().map(|test| ("test.expect", &test.expect)));
    for (key, value) in values {
        no_expression(key, &[value])?;
    }
    Ok(())
}

pub(super) fn valid_signer(value: &str) -> bool {
    value.strip_prefix(WORKFLOWS_DIRECTORY).is_some_and(|base| {
        let stem = base
            .strip_suffix(".yml")
            .or_else(|| base.strip_suffix(".yaml"));
        stem.is_some_and(|stem| !stem.is_empty())
            && base
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    })
}

pub(super) fn parse_tag_form(text: &str, channel: Channel) -> Result<TagForm, IdentityProblem> {
    let tag = TagForm::parse(text).ok_or_else(|| IdentityProblem::Tag {
        value: text.to_owned(),
    })?;
    match (&tag, channel) {
        (TagForm::Preview, Channel::Stable) => Err(IdentityProblem::PreviewTagNeedsPreviewChannel),
        (TagForm::V | TagForm::Bare | TagForm::Prefixed { .. }, Channel::Preview) => {
            Err(IdentityProblem::PreviewChannelNeedsPreviewTag)
        }
        _ => Ok(tag),
    }
}

fn tag_form(formula: &str, text: &str, channel: Channel) -> Result<TagForm, HomebrewError> {
    parse_tag_form(text, channel).map_err(|problem| HomebrewError::identity(formula, problem))
}

fn assets(
    formula: &str,
    channel: Channel,
    platforms: &BTreeMap<String, String>,
) -> Result<BTreeMap<ReleaseTarget, String>, HomebrewError> {
    if platforms.is_empty() {
        return Err(HomebrewError::platform(formula, PlatformProblem::NoneNamed));
    }
    let mut assets = BTreeMap::new();
    for (platform, asset) in platforms {
        let target = ReleaseTarget::parse(platform).ok_or_else(|| {
            HomebrewError::platform(
                formula,
                PlatformProblem::Unknown {
                    platform: platform.clone(),
                },
            )
        })?;
        assets.insert(target, asset.clone());
    }
    if !assets.contains_key(&ReleaseTarget::LinuxX64) {
        return Err(HomebrewError::platform(
            formula,
            PlatformProblem::MissingLinuxX64,
        ));
    }
    let mut templates = BTreeSet::new();
    for (target, asset) in &assets {
        if !valid_asset_template(asset) {
            return Err(HomebrewError::platform(
                formula,
                PlatformProblem::InvalidAsset {
                    platform: target.file_suffix().to_owned(),
                    asset: asset.clone(),
                },
            ));
        }
        if channel == Channel::Preview && asset.contains(VERSION_PLACEHOLDER) {
            return Err(HomebrewError::platform(
                formula,
                PlatformProblem::PreviewVersionAsset {
                    platform: target.file_suffix().to_owned(),
                    asset: asset.clone(),
                },
            ));
        }
        if !templates.insert(asset.as_str()) {
            return Err(HomebrewError::platform(
                formula,
                PlatformProblem::DuplicateAsset {
                    asset: asset.clone(),
                },
            ));
        }
    }
    Ok(assets)
}

fn linux_packages(formula: &str, packages: Vec<String>) -> Result<Vec<String>, HomebrewError> {
    if packages.len() > MAX_LINUX_PACKAGES {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::TooManyLinuxPackages,
        ));
    }
    let mut seen = BTreeSet::new();
    for package in &packages {
        if !valid_linux_package(package) {
            return Err(HomebrewError::content(
                formula,
                ContentProblem::InvalidLinuxPackage {
                    value: package.clone(),
                },
            ));
        }
        if !seen.insert(package.as_str()) {
            return Err(HomebrewError::content(
                formula,
                ContentProblem::DuplicateLinuxPackage {
                    value: package.clone(),
                },
            ));
        }
    }
    Ok(packages)
}

fn valid_linux_package(value: &str) -> bool {
    starts_alphanumeric(value)
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'+' | b'-')
        })
}

fn valid_dependency(value: &str) -> bool {
    starts_alphanumeric(value)
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'+' | b'.' | b'_' | b'@' | b'-')
        })
}

fn starts_alphanumeric(value: &str) -> bool {
    value
        .bytes()
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

pub(super) fn valid_manifest(path: &str) -> bool {
    safe_path(path) && path.rsplit('/').next() == Some("Cargo.toml")
}
