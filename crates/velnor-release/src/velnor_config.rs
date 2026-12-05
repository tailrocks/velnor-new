// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::macos_version::{MacosDeploymentTargetError, validate_macos_deployment_target};
use crate::target::DEFAULT_MACOS_DEPLOYMENT_TARGET;
use crate::ReleaseTarget;
use serde::Deserialize;
use velnor_model::WORKFLOW_NAME;

use crate::asset_name;
use crate::bundle::{ExtraBin, RawExtraBin, parse as bundle};
use crate::check::RawCheck;
use crate::error::ReleaseError;
use crate::error_family::FamilyError;
use crate::family_options::{FamilyOptions, FamilyTrigger, family_options};
use crate::release_plz::valid_package_name;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VelnorConfig {
    pub(crate) roots: Vec<String>,
    pub(crate) after: Vec<String>,
    pub(crate) pr_only_checks: Vec<String>,
    pub(crate) binaries: Vec<Binary>,
    pub(crate) family_tag: Option<String>,
    pub(crate) family: FamilyOptions,
    pub(crate) checks: Vec<RawCheck>,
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    roots: Option<Vec<String>>,
    after: Option<Vec<String>>,
    #[serde(default)]
    pr_only_checks: Vec<String>,
    #[serde(default)]
    binaries: Vec<RawBinary>,
    family_tag: Option<String>,
    family_trigger: Option<FamilyTrigger>,
    checksums_file: Option<String>,
    #[serde(default)]
    commit_file: bool,
    #[serde(default)]
    attest: bool,
    family_required_checks: Option<bool>,
    #[serde(default)]
    checks: Vec<RawCheck>,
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
        None => Raw {
            roots: None,
            after: None,
            pr_only_checks: Vec::new(),
            binaries: Vec::new(),
            family_tag: None,
            family_trigger: None,
            checksums_file: None,
            commit_file: false,
            attest: false,
            family_required_checks: None,
            checks: Vec::new(),
        },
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
    let roots = raw.roots.unwrap_or_else(|| vec![".".to_owned()]);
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
    refuse_expressions(
        "family_tag",
        &raw.family_tag
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    )?;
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
    let binaries = raw
        .binaries
        .into_iter()
        .map(binary)
        .collect::<Result<Vec<_>, _>>()?;
    for (index, entry) in binaries.iter().enumerate() {
        if binaries[..index]
            .iter()
            .any(|earlier| earlier.package == entry.package)
        {
            return Err(ReleaseError::DuplicateBinary {
                package: entry.package.clone(),
            });
        }
    }
    Ok(VelnorConfig {
        roots,
        after,
        pr_only_checks: raw.pr_only_checks,
        binaries,
        family_tag: raw.family_tag,
        family,
        checks: raw.checks,
    })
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

fn platforms(
    package: &str,
    names: Option<Vec<String>>,
) -> Result<Vec<ReleaseTarget>, ReleaseError> {
    match names {
        None => Ok(ReleaseTarget::DEFAULT.to_vec()),
        Some(names) if names.is_empty() => Err(ReleaseError::EmptyPlatforms {
            package: package.to_owned(),
        }),
        Some(names) => {
            let mut platforms = Vec::new();
            for name in names {
                let platform =
                    ReleaseTarget::parse(&name).ok_or_else(|| ReleaseError::UnknownPlatform {
                        package: package.to_owned(),
                        platform: name,
                    })?;
                if !platforms.contains(&platform) {
                    platforms.push(platform);
                }
            }
            Ok(platforms)
        }
    }
}

fn optional_platforms(
    package: &str,
    names: Vec<String>,
    platforms: &[ReleaseTarget],
) -> Result<Vec<ReleaseTarget>, ReleaseError> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let optional = self::platforms(package, Some(names))?;
    if let Some(platform) = optional
        .iter()
        .find(|platform| !platforms.contains(platform))
    {
        return Err(FamilyError::OptionalPlatformNotBuilt {
            package: package.to_owned(),
            platform: platform.file_suffix(),
        }
        .into());
    }
    if platforms.iter().all(|platform| optional.contains(platform)) {
        return Err(FamilyError::EveryPlatformOptional {
            package: package.to_owned(),
        }
        .into());
    }
    Ok(optional)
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
    let macos_deployment_target = macos_deployment_target(
        &raw.package,
        raw.macos_deployment_target,
        &platforms,
    )?;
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
    })
}

fn macos_deployment_target(
    package: &str,
    value: Option<String>,
    platforms: &[ReleaseTarget],
) -> Result<String, ReleaseError> {
    let Some(value) = value else {
        return Ok(DEFAULT_MACOS_DEPLOYMENT_TARGET.to_owned());
    };
    refuse_expressions("binaries.macos_deployment_target", &[&value])?;
    if platforms.iter().all(|platform| !platform.is_macos()) {
        return Err(ReleaseError::DeploymentTargetNeedsMacos {
            package: package.to_owned(),
        });
    }
    match validate_macos_deployment_target(&value, platforms.iter().copied()) {
        Ok(_) => Ok(value),
        Err(MacosDeploymentTargetError::Invalid) => Err(ReleaseError::InvalidDeploymentTarget {
            package: package.to_owned(),
            value,
        }),
        Err(MacosDeploymentTargetError::BelowMinimum { minimum }) => {
            Err(ReleaseError::DeploymentTargetBelowMinimum {
                package: package.to_owned(),
                value,
                minimum,
            })
        }
    }
}
