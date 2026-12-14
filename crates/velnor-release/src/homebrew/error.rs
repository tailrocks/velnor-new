// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::error_cask::CaskProblem;
use super::{FormulaVersion, HomebrewKind};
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
    DuplicateCask {
        name: String,
    },
    InvalidFormulaName {
        name: String,
    },
    ExpressionInValue {
        key: String,
        value: String,
    },
    MissingTrackedConfig,
    WorkflowTaken {
        path: String,
    },
    Identity {
        formula: String,
        problem: IdentityProblem,
    },
    Platform {
        formula: String,
        problem: PlatformProblem,
    },
    Content {
        formula: String,
        problem: ContentProblem,
    },
    CaskIdentity {
        cask: String,
        problem: IdentityProblem,
    },
    Cask {
        cask: String,
        problem: CaskProblem,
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
        kind: HomebrewKind,
        formula: String,
    },
    NoConsistentVersion {
        kind: HomebrewKind,
        formula: String,
        source: String,
    },
    Downgrade {
        kind: HomebrewKind,
        formula: String,
        existing: Box<FormulaVersion>,
        requested: Box<FormulaVersion>,
    },
    SameVersionChanged {
        kind: HomebrewKind,
        formula: String,
        version: FormulaVersion,
    },
    ChannelChanged {
        kind: HomebrewKind,
        formula: String,
    },
    HeaderTooLong {
        kind: HomebrewKind,
        formula: String,
        columns: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityProblem {
    Source { value: String },
    Signer { value: String },
    Tag { value: String },
    PreviewTagNeedsPreviewChannel,
    PreviewChannelNeedsPreviewTag,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformProblem {
    Unknown {
        platform: String,
    },
    NoneNamed,
    MissingLinuxX64,
    InvalidAsset {
        platform: String,
        asset: String,
    },
    PreviewVersionAsset {
        platform: String,
        asset: String,
    },
    DuplicateAsset {
        asset: String,
    },
    InvalidDeploymentTarget {
        value: String,
    },
    DeploymentTargetBelowMinimum {
        value: String,
        minimum: MacosVersion,
    },
    DeploymentTargetNeedsMacos,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContentProblem {
    InvalidLinuxPackage { value: String },
    DuplicateLinuxPackage { value: String },
    TooManyLinuxPackages,
    InvalidBin { bin: String },
    InvalidManifest { path: String },
    InvalidDependency { dependency: String },
    SelfConflict,
    DuplicateConflict { other: String },
    UnknownConflict { other: String },
    MissingConflict { missing: String },
    InvalidTestArgument { value: String },
    InvalidTestExpectation,
}

impl HomebrewError {
    pub(crate) fn identity(formula: &str, problem: IdentityProblem) -> Self {
        Self::Identity {
            formula: formula.to_owned(),
            problem,
        }
    }

    pub(crate) fn platform(formula: &str, problem: PlatformProblem) -> Self {
        Self::Platform {
            formula: formula.to_owned(),
            problem,
        }
    }

    pub(crate) fn content(formula: &str, problem: ContentProblem) -> Self {
        Self::Content {
            formula: formula.to_owned(),
            problem,
        }
    }

    pub(crate) fn cask_identity(cask: &str, problem: IdentityProblem) -> Self {
        Self::CaskIdentity {
            cask: cask.to_owned(),
            problem,
        }
    }

    pub(crate) fn cask(cask: &str, problem: CaskProblem) -> Self {
        Self::Cask {
            cask: cask.to_owned(),
            problem,
        }
    }
}

const PREFIX: &str = ".velnor/homebrew.toml: ";

impl fmt::Display for HomebrewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(result) = self.fmt_formula(f) {
            return result;
        }
        if !matches!(self, Self::WorkflowTaken { .. }) {
            f.write_str(PREFIX)?;
        }
        match self {
            Self::InvalidToml { message } => write!(f, "invalid TOML ({message})"),
            Self::WrongSchema { found } => write!(f, "schema must be 1, found {found}"),
            Self::NoFormulas => f.write_str("lists neither [[formula]] nor [[cask]]"),
            Self::InvalidBotApp { value } => write!(
                f,
                "bot_app is missing or {value:?} is not an App slug of lower-case letters, digits and '-'"
            ),
            Self::DuplicateFormula { name } => write!(f, "formula {name:?} appears twice"),
            Self::DuplicateCask { name } => write!(f, "cask {name:?} appears twice"),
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
            Self::WorkflowTaken { path } => {
                write!(f, "{path} is taken by another generated workflow")
            }
            Self::Identity { formula, problem } => write!(f, "formula {formula} {problem}"),
            Self::Platform { formula, problem } => write!(f, "formula {formula} {problem}"),
            Self::Content { formula, problem } => write!(f, "formula {formula} {problem}"),
            Self::CaskIdentity { cask, problem } => write!(f, "cask {cask} {problem}"),
            Self::Cask { cask, problem } => write!(f, "cask {cask} {problem}"),
            Self::MissingMetadata { .. }
            | Self::MalformedManifest { .. }
            | Self::UnsupportedLicense { .. }
            | Self::InvalidDescription { .. }
            | Self::ControlCharacter
            | Self::FormulaTooLarge { .. }
            | Self::NoConsistentVersion { .. }
            | Self::Downgrade { .. }
            | Self::SameVersionChanged { .. }
            | Self::ChannelChanged { .. }
            | Self::HeaderTooLong { .. } => Ok(()),
        }
    }
}

impl fmt::Display for IdentityProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source { value } => {
                write!(f, "has source {value:?}, which must look like owner/name")
            }
            Self::Signer { value } => write!(
                f,
                "has signer {value:?}, which must be a workflow file directly under .github/workflows/"
            ),
            Self::Tag { value } => write!(
                f,
                "has tag {value:?}; only \"v{{{{ version }}}}\", \"{{{{ version }}}}\", \"<prefix>v{{{{ version }}}}\" with a prefix such as \"tools-\" and \"preview-{{{{ commit }}}}\" are supported"
            ),
            Self::PreviewTagNeedsPreviewChannel => {
                f.write_str("has tag \"preview-{{ commit }}\", which needs channel = \"preview\"")
            }
            Self::PreviewChannelNeedsPreviewTag => {
                f.write_str("has channel \"preview\", which needs tag = \"preview-{{ commit }}\"")
            }
        }
    }
}

impl fmt::Display for PlatformProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { platform } => write!(f, "names unknown platform {platform:?}"),
            Self::NoneNamed => f.write_str("must name at least one platform"),
            Self::MissingLinuxX64 => {
                f.write_str("needs linux-x64 for the generated Homebrew install and test gate")
            }
            Self::InvalidAsset { platform, asset } => write!(
                f,
                "has asset {asset:?} for {platform}, which must be a .tar.gz file name of letters, digits, '.', '_', '-' and {{{{ version }}}}"
            ),
            Self::PreviewVersionAsset { platform, asset } => write!(
                f,
                "has asset {asset:?} for {platform}, which cannot hold {{{{ version }}}} on the preview channel"
            ),
            Self::DuplicateAsset { asset } => {
                write!(f, "gives two platforms the asset template {asset:?}")
            }
            Self::InvalidDeploymentTarget { value } => write!(
                f,
                "has macos_deployment_target {value:?}, which must look like \"11.0\""
            ),
            Self::DeploymentTargetBelowMinimum { value, minimum } => write!(
                f,
                "has macos_deployment_target {value:?}, which must be at least {minimum} for its macOS platforms"
            ),
            Self::DeploymentTargetNeedsMacos => {
                f.write_str("sets macos_deployment_target, which needs a macos platform")
            }
        }
    }
}

impl fmt::Display for ContentProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLinuxPackage { value } => write!(
                f,
                "has linux_packages entry {value:?}, which is not an Ubuntu package name"
            ),
            Self::DuplicateLinuxPackage { value } => {
                write!(f, "lists linux_packages entry {value:?} twice")
            }
            Self::TooManyLinuxPackages => f.write_str("lists more than 32 linux_packages"),
            Self::InvalidBin { bin } => {
                write!(f, "has bin {bin:?}, which is not a valid binary name")
            }
            Self::InvalidManifest { path } => write!(
                f,
                "has manifest {path:?}, which must be a relative path ending in Cargo.toml without .."
            ),
            Self::InvalidDependency { dependency } => write!(
                f,
                "depends on {dependency:?}, which is not a valid Homebrew formula name"
            ),
            Self::SelfConflict => f.write_str("conflicts with itself"),
            Self::DuplicateConflict { other } => {
                write!(f, "lists {other:?} in conflicts_with twice")
            }
            Self::UnknownConflict { other } => write!(
                f,
                "conflicts with {other:?}, which is not another [[formula]] of this file"
            ),
            Self::MissingConflict { missing } => {
                write!(f, "must list {missing:?} in conflicts_with")
            }
            Self::InvalidTestArgument { value } => write!(
                f,
                "has test argument {value:?}, which must match [A-Za-z0-9._=:/@%+-]+"
            ),
            Self::InvalidTestExpectation => {
                f.write_str("has an empty test expectation or one with a control character")
            }
        }
    }
}

impl std::error::Error for HomebrewError {}
