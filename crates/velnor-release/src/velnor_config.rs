// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ReleaseTarget;
use crate::macos_keys::macos_deployment_target;
use serde::Deserialize;
use velnor_model::WORKFLOW_NAME;

use crate::asset::RawAsset;
use crate::asset_name;
use crate::binary_platforms::{optional_platforms, platforms};
use crate::build_setup::build_setup;
use crate::bundle::{ExtraBin, RawExtraBin, parse as bundle};
use crate::check::RawCheck;
use crate::error::ReleaseError;
use crate::error_family::FamilyError;
use crate::family_options::{FamilyOptions, FamilyTrigger, family_options};
use crate::preview::{PreviewPlan, RawPreview, parse_optional_preview};
use crate::release_plz::valid_package_name;
use crate::ruleset::DEFAULT_RELEASE_APP_SLUG;
use crate::tap::TapConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BinaryFormat {
    Archive,
    Raw,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Checksum {
    Sha256,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Libc {
    Gnu,
    Musl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent key of a [[binaries]] entry"
)]
pub(crate) struct Binary {
    pub(crate) package: String,
    pub(crate) bin: String,
    pub(crate) platforms: Vec<ReleaseTarget>,
    pub(crate) optional_platforms: Vec<ReleaseTarget>,
    pub(crate) bins: Vec<ExtraBin>,
    pub(crate) include: Vec<String>,
    pub(crate) format: BinaryFormat,
    pub(crate) libc: Libc,
    pub(crate) attest: bool,
    pub(crate) smoke: bool,
    pub(crate) commit_file: bool,
    pub(crate) checksum_files: Option<Checksum>,
    pub(crate) member_digests: Option<Checksum>,
    pub(crate) profile: Option<String>,
    pub(crate) asset_name: Option<String>,
    pub(crate) macos_deployment_target: String,
    pub(crate) macos_runner: bool,
    pub(crate) build_setup: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VelnorConfig {
    pub(crate) roots: Vec<String>,
    pub(crate) after: Vec<String>,
    pub(crate) pr_only_checks: Vec<String>,
    pub(crate) binaries: Vec<Binary>,
    pub(crate) assets: Vec<RawAsset>,
    pub(crate) family_tag: Option<String>,
    pub(crate) family: FamilyOptions,
    pub(crate) preview: Option<PreviewPlan>,
    pub(crate) checks: Vec<RawCheck>,
    pub(crate) zigbuild_tools_task: Option<String>,
    pub(crate) app_slug: String,
    pub(crate) tap: Option<TapConfig>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent key of a [[binaries]] entry"
)]
struct RawBinary {
    package: String,
    bin: Option<String>,
    platforms: Option<Vec<String>>,
    #[serde(default)]
    optional_platforms: Vec<String>,
    format: Option<BinaryFormat>,
    target: Option<Libc>,
    #[serde(default)]
    attest: bool,
    #[serde(default)]
    smoke: bool,
    #[serde(default)]
    commit_file: bool,
    checksum_files: Option<Checksum>,
    member_digests: Option<Checksum>,
    profile: Option<String>,
    asset_name: Option<String>,
    macos_deployment_target: Option<String>,
    #[serde(default)]
    macos_runner: bool,
    #[serde(default)]
    bins: Vec<RawExtraBin>,
    #[serde(default)]
    include: Vec<String>,
    build_setup: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Raw {
    roots: Option<Vec<String>>,
    after: Option<Vec<String>>,
    #[serde(default)]
    pr_only_checks: Vec<String>,
    #[serde(default)]
    binaries: Vec<RawBinary>,
    #[serde(default)]
    assets: Vec<RawAsset>,
    family_tag: Option<String>,
    family_trigger: Option<FamilyTrigger>,
    checksums_file: Option<String>,
    #[serde(default)]
    commit_file: bool,
    #[serde(default)]
    attest: bool,
    family_required_checks: Option<bool>,
    preview: Option<RawPreview>,
    #[serde(default)]
    checks: Vec<RawCheck>,
    zigbuild_tools_task: Option<String>,
    release_app_slug: Option<String>,
    tap: Option<TapConfig>,
}

const MAX_APP_SLUG_LENGTH: usize = 64;
pub const SHARED_BOT_SLUGS: &[&str] = &["github-actions", "dependabot"];

#[must_use]
pub fn valid_app_slug(value: &str) -> bool {
    value.len() <= MAX_APP_SLUG_LENGTH
        && !SHARED_BOT_SLUGS.contains(&value)
        && value.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn app_slug(value: Option<String>) -> Result<String, ReleaseError> {
    let Some(value) = value else {
        return Ok(DEFAULT_RELEASE_APP_SLUG.to_owned());
    };
    refuse_expressions("release_app_slug", &[&value])?;
    if valid_app_slug(&value) {
        Ok(value)
    } else {
        Err(ReleaseError::InvalidAppSlug { value })
    }
}

pub(crate) fn refuse_expressions(key: &str, values: &[&str]) -> Result<(), ReleaseError> {
    match values.iter().find(|value| value.contains("${{")) {
        Some(value) => Err(ReleaseError::ExpressionInValue {
            key: key.to_owned(),
            value: (*value).to_owned(),
        }),
        None => Ok(()),
    }
}

pub(crate) fn parse(text: Option<&str>) -> Result<VelnorConfig, ReleaseError> {
    let raw = match text {
        Some(text) => toml::from_str::<Raw>(text).map_err(|error| ReleaseError::InvalidToml {
            file: ".velnor/release.toml".to_owned(),
            message: error.to_string(),
        })?,
        None => Raw::default(),
    };
    let after = raw.after.unwrap_or_else(|| vec![WORKFLOW_NAME.to_owned()]);
    refuse_expressions("pr_only_checks", &text_refs(&raw.pr_only_checks))?;
    for (index, name) in raw.pr_only_checks.iter().enumerate() {
        let problem = if name.trim().is_empty() {
            "is blank; name a required check or remove the entry"
        } else if raw.pr_only_checks[..index].contains(name) {
            "repeats an earlier entry; remove the duplicate"
        } else {
            continue;
        };
        return Err(ReleaseError::InvalidToml {
            file: ".velnor/release.toml".to_owned(),
            message: format!("pr_only_checks[{index}] {problem}"),
        });
    }
    refuse_expressions("after", &text_refs(&after))?;
    if after.is_empty() || after.iter().any(|name| name.trim().is_empty()) {
        return Err(ReleaseError::EmptyAfter);
    }
    let roots = parse_roots(raw.roots)?;
    refuse_expressions(
        "zigbuild_tools_task",
        raw.zigbuild_tools_task.as_deref().as_slice(),
    )?;
    refuse_expressions("family_tag", raw.family_tag.as_deref().as_slice())?;
    let app_slug = app_slug(raw.release_app_slug)?;
    let preview = parse_optional_preview(raw.preview, raw.family_tag.is_some())?;
    if raw.tap.is_some() && raw.family_tag.is_none() {
        return Err(FamilyError::NeedsFamilyTag { key: "tap" }.into());
    }
    if !raw.assets.is_empty() && raw.family_tag.is_none() {
        return Err(FamilyError::NeedsFamilyTag { key: "assets" }.into());
    }
    if let Some(tap) = &raw.tap {
        tap.refuse_expressions()?;
    }
    let family = family_options(
        raw.family_tag.is_some(),
        raw.family_trigger,
        raw.checksums_file,
        raw.commit_file,
        raw.attest,
        raw.family_required_checks,
    )?;
    if !family.required_checks && !raw.pr_only_checks.is_empty() {
        return Err(FamilyError::RequiredChecksOffWithPrOnlyChecks.into());
    }
    let binaries = binaries(raw.binaries)?;
    Ok(VelnorConfig {
        roots,
        after,
        pr_only_checks: raw.pr_only_checks,
        binaries,
        assets: raw.assets,
        family_tag: raw.family_tag,
        family,
        preview,
        checks: raw.checks,
        zigbuild_tools_task: raw.zigbuild_tools_task,
        app_slug,
        tap: raw.tap,
    })
}

fn parse_roots(raw: Option<Vec<String>>) -> Result<Vec<String>, ReleaseError> {
    let roots = raw.unwrap_or_else(|| vec![".".to_owned()]);
    if roots.is_empty() {
        return Err(ReleaseError::EmptyRoots);
    }
    refuse_expressions("roots", &text_refs(&roots))?;
    if let Some(root) = roots.iter().find(|root| {
        root.as_str() != "."
            && (root.is_empty()
                || root.starts_with(['/', '-'])
                || root.split('/').any(|part| matches!(part, "" | "." | "..")))
    }) {
        return Err(ReleaseError::UnsafeRoot { root: root.clone() });
    }
    Ok(roots)
}

fn text_refs(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

/// Names Cargo reserves, or that would build into a directory another profile or
/// Cargo itself owns. `dev`, `test` and `bench` land in `target/debug`; the rest are
/// refused by Cargo or collide with its own `target` subdirectories.
const RESERVED_PROFILES: &[&str] = &[
    "dev",
    "test",
    "bench",
    "debug",
    "doc",
    "build-override",
    "package",
    "deps",
    "examples",
    "build",
    "incremental",
];

fn profile(package: &str, name: Option<String>) -> Result<Option<String>, ReleaseError> {
    let Some(name) = name else {
        return Ok(None);
    };
    refuse_expressions("binaries.profile", &[&name])?;
    if !valid_package_name(&name) || RESERVED_PROFILES.contains(&name.as_str()) {
        return Err(ReleaseError::InvalidProfile(package.to_owned(), name));
    }
    Ok(Some(name))
}

fn binaries(raw: Vec<RawBinary>) -> Result<Vec<Binary>, ReleaseError> {
    let parsed = raw.into_iter().map(binary).collect::<Result<Vec<_>, _>>()?;
    for (index, entry) in parsed.iter().enumerate() {
        if parsed[..index]
            .iter()
            .any(|earlier| earlier.package == entry.package)
        {
            return Err(ReleaseError::DuplicateBinary {
                package: entry.package.clone(),
            });
        }
    }
    Ok(parsed)
}

fn binary(raw: RawBinary) -> Result<Binary, ReleaseError> {
    refuse_expressions("binaries.package", &[&raw.package])?;
    let bin = raw.bin.unwrap_or_else(|| raw.package.clone());
    refuse_expressions("binaries.bin", &[&bin])?;
    if !valid_package_name(&bin) {
        return Err(ReleaseError::InvalidBinName {
            package: raw.package,
            bin,
        });
    }
    let profile = profile(&raw.package, raw.profile)?;
    if let Some(template) = &raw.asset_name
        && !asset_name::valid(template)
    {
        return Err(ReleaseError::InvalidAssetName {
            package: raw.package,
            template: template.clone(),
        });
    }
    let platforms = platforms(&raw.package, raw.platforms)?;
    let optional_platforms = optional_platforms(&raw.package, raw.optional_platforms, &platforms)?;
    let macos_deployment_target =
        macos_deployment_target(&raw.package, raw.macos_deployment_target, &platforms)?;
    if raw.macos_runner && platforms.iter().all(|platform| !platform.is_macos()) {
        return Err(ReleaseError::MacosRunnerNeedsMacos {
            package: raw.package,
        });
    }
    let format = raw.format.unwrap_or(BinaryFormat::Archive);
    let libc = raw.target.unwrap_or(match format {
        BinaryFormat::Archive => Libc::Musl,
        BinaryFormat::Raw => Libc::Gnu,
    });
    let build_setup = build_setup(&raw.package, raw.build_setup, &platforms, libc)?;
    if raw.target == Some(Libc::Musl) && platforms.iter().all(|platform| !platform.is_linux()) {
        return Err(ReleaseError::MuslNeedsLinux {
            package: raw.package,
        });
    }
    if format == BinaryFormat::Raw && raw.checksum_files.is_some() {
        return Err(ReleaseError::KeyNeedsFormat {
            package: raw.package,
            key: "checksum_files",
            format: "archive",
        });
    }
    if format == BinaryFormat::Raw && raw.member_digests.is_some() {
        return Err(ReleaseError::KeyNeedsFormat {
            package: raw.package,
            key: "member_digests",
            format: "archive",
        });
    }
    let (bins, include) = bundle(&raw.package, &bin, raw.bins, raw.include)?;
    if format == BinaryFormat::Raw
        && let Some(path) = include.first()
    {
        return Err(ReleaseError::InvalidBundle {
            package: raw.package,
            entry: path.clone(),
            reason: "cannot be included in a raw binary, which publishes only executables",
        });
    }
    Ok(Binary {
        package: raw.package,
        bin,
        platforms,
        optional_platforms,
        bins,
        include,
        format,
        libc,
        attest: raw.attest,
        smoke: raw.smoke,
        commit_file: raw.commit_file,
        checksum_files: raw.checksum_files,
        member_digests: raw.member_digests,
        profile,
        asset_name: raw.asset_name,
        macos_deployment_target,
        macos_runner: raw.macos_runner,
        build_setup,
    })
}
