// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::MacosVersion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaskProblem {
    InvalidApp {
        value: String,
    },
    InvalidDisplayName,
    InvalidManifest {
        path: String,
    },
    PartialExplicitMetadata,
    ConflictingMetadataSources,
    EmptyExplicitField {
        field: &'static str,
    },
    ControlCharacter {
        field: &'static str,
    },
    InvalidCaveats,
    UnknownPlatform {
        platform: String,
    },
    NoneNamed,
    NeedsMacosPlatform,
    UnsupportedPlatform {
        platform: String,
    },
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
    SelfConflict,
    DuplicateConflict {
        other: String,
    },
    UnknownConflict {
        other: String,
    },
    FormulaConflict {
        other: String,
    },
    MissingConflict {
        missing: String,
    },
    MissingArchive {
        platform: String,
    },
}

impl fmt::Display for CaskProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidApp { value } => write!(
                f,
                "has app {value:?}, which must be a clean *.app bundle name without paths, leading, trailing, repeated or non-space whitespace, quotes or interpolations"
            ),
            Self::InvalidDisplayName => {
                f.write_str("has an empty display_name or one with a control character")
            }
            Self::InvalidManifest { path } => write!(
                f,
                "has manifest {path:?}, which must be a relative path ending in Cargo.toml without .."
            ),
            Self::PartialExplicitMetadata => {
                f.write_str("sets only one of desc and homepage; set both or omit both")
            }
            Self::ConflictingMetadataSources => {
                f.write_str("cannot set both manifest and explicit desc/homepage")
            }
            Self::EmptyExplicitField { field } => {
                write!(f, "has an empty {field}")
            }
            Self::ControlCharacter { field } => {
                write!(f, "has {field} containing a control character")
            }
            Self::InvalidCaveats => f.write_str(
                "has caveats that is empty, contains a control character, or contains an EOS terminator line",
            ),
            Self::UnknownPlatform { platform } => write!(f, "names unknown platform {platform:?}"),
            Self::NoneNamed | Self::NeedsMacosPlatform => {
                f.write_str("must name at least one macOS platform")
            }
            Self::UnsupportedPlatform { platform } => {
                write!(f, "names unsupported Linux platform {platform:?}")
            }
            Self::InvalidAsset { platform, asset } => write!(
                f,
                "has asset {asset:?} for {platform}, which must be a .zip or .dmg file name of letters, digits, '.', '_', '-' and {{{{ version }}}}"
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
            Self::SelfConflict => f.write_str("conflicts with itself"),
            Self::DuplicateConflict { other } => {
                write!(f, "lists {other:?} in conflicts_with twice")
            }
            Self::UnknownConflict { other } => write!(
                f,
                "conflicts with {other:?}, which is not another [[cask]] of this file"
            ),
            Self::FormulaConflict { other } => write!(
                f,
                "conflicts with {other:?}, which is a [[formula]] rather than a [[cask]]"
            ),
            Self::MissingConflict { missing } => {
                write!(f, "must list {missing:?} in conflicts_with")
            }
            Self::MissingArchive { platform } => {
                write!(f, "is missing the release archive for {platform}")
            }
        }
    }
}
