// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::Version;
use crate::MacosVersion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomebrewError {
    InvalidToml {
        message: String,
    },
    WrongSchema {
        found: i64,
    },
    NoFormulas,
    InvalidBotApp {
        value: String,
    },
    DuplicateFormula {
        name: String,
    },
    InvalidFormulaName {
        name: String,
    },
    InvalidSource {
        formula: String,
        value: String,
    },
    InvalidSigner {
        formula: String,
        value: String,
    },
    UnsupportedTag {
        formula: String,
        value: String,
    },
    PreviewTagNeedsPreviewChannel {
        formula: String,
    },
    PreviewChannelNeedsPreviewTag {
        formula: String,
    },
    UnknownPlatform {
        formula: String,
        platform: String,
    },
    NoPlatforms {
        formula: String,
    },
    MissingLinuxX64 {
        formula: String,
    },
    InvalidAsset {
        formula: String,
        platform: String,
        asset: String,
    },
    DuplicateAsset {
        formula: String,
        asset: String,
    },
    InvalidLinuxPackage {
        formula: String,
        value: String,
    },
    DuplicateLinuxPackage {
        formula: String,
        value: String,
    },
    TooManyLinuxPackages {
        formula: String,
    },
    InvalidBin {
        formula: String,
        bin: String,
    },
    InvalidManifest {
        formula: String,
        path: String,
    },
    InvalidDependency {
        formula: String,
        dependency: String,
    },
    InvalidTestArgument {
        formula: String,
        value: String,
    },
    InvalidTestExpectation {
        formula: String,
    },
    InvalidDeploymentTarget {
        formula: String,
        value: String,
    },
    DeploymentTargetBelowMinimum {
        formula: String,
        value: String,
        minimum: MacosVersion,
    },
    DeploymentTargetNeedsMacos {
        formula: String,
    },
    ExpressionInValue {
        key: String,
        value: String,
    },
    MissingTrackedConfig,
    WorkflowTaken {
        path: String,
    },
    MissingMetadata {
        field: &'static str,
        manifest: String,
    },
    MalformedManifest {
        manifest: String,
    },
    UnsupportedLicense {
        license: String,
    },
    InvalidDescription {
        formula: String,
    },
    ControlCharacter,
    FormulaTooLarge {
        formula: String,
    },
    NoConsistentVersion {
        formula: String,
        source: String,
    },
    Downgrade {
        formula: String,
        existing: Version,
        requested: Version,
    },
    SameVersionChanged {
        formula: String,
        version: Version,
    },
    ChannelNotSupported {
        formula: String,
    },
}

const PREFIX: &str = ".velnor/homebrew.toml: ";

impl fmt::Display for HomebrewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Self::WorkflowTaken { path } = self {
            return write!(f, "{path} is taken by another generated workflow");
        }
        if let Some(result) = self.fmt_formula(f) {
            return result;
        }
        f.write_str(PREFIX)?;
        match self {
            Self::InvalidToml { message } => write!(f, "invalid TOML ({message})"),
            Self::WrongSchema { found } => write!(f, "schema must be 1, found {found}"),
            Self::NoFormulas => f.write_str("lists no [[formula]]"),
            Self::InvalidBotApp { value } => write!(
                f,
                "bot_app is missing or {value:?} is not an App slug of lower-case letters, digits and '-'"
            ),
            Self::DuplicateFormula { name } => write!(f, "formula {name:?} appears twice"),
            Self::InvalidFormulaName { name } => write!(
                f,
                "formula name {name:?} must match [a-z][a-z0-9]*(-[a-z0-9]+)* and be at most 64 characters"
            ),
            Self::ExpressionInValue { key, value } => {
                write!(f, "value {value:?} of {key} holds an expression")
            }
            Self::MissingTrackedConfig => {
                f.write_str("tracked config is missing from the checkout")
            }
            Self::WorkflowTaken { .. } => Ok(()),
            other => other.fmt_identity(f),
        }
    }
}

impl HomebrewError {
    fn fmt_identity(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSource { formula, value } => write!(
                f,
                "formula {formula} has source {value:?}, which must look like owner/name"
            ),
            Self::InvalidSigner { formula, value } => write!(
                f,
                "formula {formula} has signer {value:?}, which must be a workflow file directly under .github/workflows/"
            ),
            Self::UnsupportedTag { formula, value } => write!(
                f,
                "formula {formula} has tag {value:?}; only \"v{{{{ version }}}}\", \"{{{{ version }}}}\", \"<prefix>v{{{{ version }}}}\" with a prefix such as \"tools-\" and \"preview-{{{{ commit }}}}\" are supported"
            ),
            Self::PreviewTagNeedsPreviewChannel { formula } => write!(
                f,
                "formula {formula} has tag \"preview-{{{{ commit }}}}\", which needs channel = \"preview\""
            ),
            Self::PreviewChannelNeedsPreviewTag { formula } => write!(
                f,
                "formula {formula} has channel \"preview\", which needs tag = \"preview-{{{{ commit }}}}\""
            ),
            Self::UnknownPlatform { formula, platform } => {
                write!(f, "formula {formula} names unknown platform {platform:?}")
            }
            Self::NoPlatforms { formula } => {
                write!(f, "formula {formula} must name at least one platform")
            }
            Self::MissingLinuxX64 { formula } => write!(
                f,
                "formula {formula} needs linux-x64 for the generated Homebrew install and test gate"
            ),
            Self::InvalidAsset {
                formula,
                platform,
                asset,
            } => write!(
                f,
                "formula {formula} has asset {asset:?} for {platform}, which must be a .tar.gz file name of letters, digits, '.', '_', '-' and {{{{ version }}}}"
            ),
            Self::DuplicateAsset { formula, asset } => write!(
                f,
                "formula {formula} gives two platforms the asset template {asset:?}"
            ),
            other => other.fmt_contents(f),
        }
    }

    fn fmt_contents(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLinuxPackage { formula, value } => write!(
                f,
                "formula {formula} has linux_packages entry {value:?}, which is not an Ubuntu package name"
            ),
            Self::DuplicateLinuxPackage { formula, value } => write!(
                f,
                "formula {formula} lists linux_packages entry {value:?} twice"
            ),
            Self::TooManyLinuxPackages { formula } => {
                write!(f, "formula {formula} lists more than 32 linux_packages")
            }
            Self::InvalidBin { formula, bin } => write!(
                f,
                "formula {formula} has bin {bin:?}, which is not a valid binary name"
            ),
            Self::InvalidManifest { formula, path } => write!(
                f,
                "formula {formula} has manifest {path:?}, which must be a relative path ending in Cargo.toml without .."
            ),
            Self::InvalidDependency {
                formula,
                dependency,
            } => write!(
                f,
                "formula {formula} depends on {dependency:?}, which is not a valid Homebrew formula name"
            ),
            Self::InvalidTestArgument { formula, value } => write!(
                f,
                "formula {formula} has test argument {value:?}, which must match [A-Za-z0-9._=:/@%+-]+"
            ),
            Self::InvalidTestExpectation { formula } => write!(
                f,
                "formula {formula} has an empty test expectation or one with a control character"
            ),
            Self::InvalidDeploymentTarget { formula, value } => write!(
                f,
                "formula {formula} has macos_deployment_target {value:?}, which must look like \"11.0\""
            ),
            Self::DeploymentTargetBelowMinimum {
                formula,
                value,
                minimum,
            } => write!(
                f,
                "formula {formula} has macos_deployment_target {value:?}, which must be at least {minimum} for its macOS platforms"
            ),
            Self::DeploymentTargetNeedsMacos { formula } => write!(
                f,
                "formula {formula} sets macos_deployment_target, which needs a macos platform"
            ),
            Self::InvalidToml { .. }
            | Self::WrongSchema { .. }
            | Self::NoFormulas
            | Self::InvalidBotApp { .. }
            | Self::DuplicateFormula { .. }
            | Self::InvalidFormulaName { .. }
            | Self::InvalidSource { .. }
            | Self::InvalidSigner { .. }
            | Self::UnsupportedTag { .. }
            | Self::PreviewTagNeedsPreviewChannel { .. }
            | Self::PreviewChannelNeedsPreviewTag { .. }
            | Self::UnknownPlatform { .. }
            | Self::NoPlatforms { .. }
            | Self::MissingLinuxX64 { .. }
            | Self::InvalidAsset { .. }
            | Self::DuplicateAsset { .. }
            | Self::ExpressionInValue { .. }
            | Self::MissingTrackedConfig
            | Self::WorkflowTaken { .. }
            | Self::MissingMetadata { .. }
            | Self::MalformedManifest { .. }
            | Self::UnsupportedLicense { .. }
            | Self::InvalidDescription { .. }
            | Self::ControlCharacter
            | Self::FormulaTooLarge { .. }
            | Self::NoConsistentVersion { .. }
            | Self::Downgrade { .. }
            | Self::SameVersionChanged { .. }
            | Self::ChannelNotSupported { .. } => Ok(()),
        }
    }
}

impl std::error::Error for HomebrewError {}
