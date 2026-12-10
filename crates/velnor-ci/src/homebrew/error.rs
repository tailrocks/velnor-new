// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use velnor_release::HomebrewError;

use super::archive::ArchiveError;
use super::elf::ElfError;
use crate::error::CiError;
use crate::macho::MachoError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Homebrew(HomebrewError),
    Ci(CiError),
    ReleaseIsDraft {
        source: String,
        tag: String,
    },
    ReleaseIsPrerelease {
        source: String,
        tag: String,
    },
    ReleaseTagMismatchesForm {
        formula: String,
        source: String,
        tag: String,
    },
    ReleaseTagDiffers {
        requested: String,
        found: String,
    },
    InvalidAssetName {
        formula: String,
        asset: String,
    },
    DuplicateExpandedAsset {
        formula: String,
        asset: String,
    },
    DateVersionAsset {
        formula: String,
        asset: String,
    },
    DuplicateReleaseAsset {
        asset: String,
    },
    MissingAsset {
        tag: String,
        asset: String,
    },
    InvalidSums(CiError),
    MissingSumsRow {
        archive: String,
    },
    DigestMismatch {
        archive: String,
        actual: String,
        expected: String,
    },
    Attestation {
        archive: String,
        failure: CiError,
    },
    Archive {
        archive: String,
        failure: ArchiveError,
    },
    Macho {
        archive: String,
        failure: MachoError,
    },
    Elf {
        archive: String,
        failure: ElfError,
    },
    TagMoved {
        tag: String,
        first: String,
        second: String,
    },
    WorkspaceOutsideRepository {
        manifest: String,
        workspace: String,
    },
    WorkspaceMissing {
        manifest: String,
    },
    ManifestMissing {
        manifest: String,
    },
}

impl From<HomebrewError> for UpdateError {
    fn from(error: HomebrewError) -> Self {
        Self::Homebrew(error)
    }
}

impl From<CiError> for UpdateError {
    fn from(error: CiError) -> Self {
        Self::Ci(error)
    }
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Homebrew(error) => error.fmt(f),
            Self::Ci(error) | Self::InvalidSums(error) => error.fmt(f),
            Self::ReleaseIsDraft { source, tag } => {
                write!(f, "release {tag} of {source} is a draft")
            }
            Self::ReleaseIsPrerelease { source, tag } => {
                write!(f, "release {tag} of {source} is a pre-release")
            }
            Self::ReleaseTagMismatchesForm {
                formula,
                source,
                tag,
            } => write!(
                f,
                "release {tag} of {source} does not match the tag form of {formula}"
            ),
            Self::ReleaseTagDiffers { requested, found } => {
                write!(f, "release {found} was answered for the tag {requested}")
            }
            Self::InvalidAssetName { formula, asset } => {
                write!(
                    f,
                    "formula {formula} has asset {asset:?}, which is not a .tar.gz file name"
                )
            }
            Self::DuplicateExpandedAsset { formula, asset } => {
                write!(
                    f,
                    "formula {formula} gives two platforms the asset {asset:?}"
                )
            }
            Self::DateVersionAsset { formula, asset } => write!(
                f,
                "formula {formula} has asset {asset:?}, which Homebrew would read as a date version"
            ),
            Self::DuplicateReleaseAsset { asset } => {
                write!(f, "the release has more than one asset named {asset}")
            }
            Self::MissingAsset { tag, asset } => {
                write!(f, "release {tag} has no asset named {asset}")
            }
            Self::MissingSumsRow { archive } => {
                write!(f, "SHA256SUMS has no row for {archive}")
            }
            Self::DigestMismatch {
                archive,
                actual,
                expected,
            } => write!(
                f,
                "archive {archive}: digest {actual} differs from SHA256SUMS {expected}"
            ),
            Self::Attestation { archive, failure } => {
                write!(f, "attestation of {archive} failed: {failure}")
            }
            Self::Archive { archive, failure } => {
                write!(f, "archive {archive} is refused: {failure:?}")
            }
            Self::Elf { archive, failure } => {
                write!(f, "archive {archive}: {failure:?}")
            }
            Self::Macho { archive, failure } => {
                write!(f, "archive {archive}: {failure}")
            }
            Self::TagMoved { tag, first, second } => write!(
                f,
                "tag {tag} moved from {first} to {second} while the formula was rendered"
            ),
            Self::WorkspaceOutsideRepository {
                manifest,
                workspace,
            } => write!(
                f,
                "the workspace {workspace:?} of {manifest} is not a directory inside the repository"
            ),
            Self::ManifestMissing { manifest } => {
                write!(f, "{manifest} does not exist at the tag")
            }
            Self::WorkspaceMissing { manifest } => {
                write!(
                    f,
                    "no workspace manifest holds the inherited fields of {manifest}"
                )
            }
        }
    }
}

impl std::error::Error for UpdateError {}
