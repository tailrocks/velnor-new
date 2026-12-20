// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::ReleaseError;
use crate::tap::TapError;

impl fmt::Display for TapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRepo { value } => write!(
                f,
                ".velnor/release.toml: [tap] repo {value:?} must look like owner/homebrew-name"
            ),
            Self::EmptyFormulas => write!(
                f,
                ".velnor/release.toml: [tap] formulas is empty; leave the key out to notify every binary"
            ),
            Self::EmptyCasks => write!(
                f,
                ".velnor/release.toml: [tap] casks is empty; leave the key out if there are no casks to notify"
            ),
            Self::UnknownFormula { value } => write!(
                f,
                ".velnor/release.toml: [tap] formulas names {value:?}, which is not the bin of a [[binaries]] entry"
            ),
            Self::AmbiguousFormula { value } => write!(
                f,
                ".velnor/release.toml: [tap] formulas names {value:?}, which matches more than one [[binaries]] entry"
            ),
            Self::DuplicateFormula { value } => write!(
                f,
                ".velnor/release.toml: [tap] formulas lists {value:?} twice"
            ),
            Self::DuplicateCask { value } => {
                write!(f, ".velnor/release.toml: [tap] casks lists {value:?} twice")
            }
            Self::TooManyFormulas { count } => write!(
                f,
                ".velnor/release.toml: [tap] formulas selects {count} binaries, at most 50 are supported per tap notification"
            ),
            Self::TooManyCasks { count } => write!(
                f,
                ".velnor/release.toml: [tap] casks selects {count} casks, at most 50 are supported per tap notification"
            ),
            Self::InvalidFormulaName { value } => write!(
                f,
                ".velnor/release.toml: [tap] formula {value:?} is not a valid formula name"
            ),
            Self::InvalidCaskName { value } => write!(
                f,
                ".velnor/release.toml: [tap] cask {value:?} is not a valid cask name"
            ),
            Self::PreviewFormulaName { formula } => write!(
                f,
                ".velnor/release.toml: [tap] formula {formula:?} plus -preview is not a valid formula name (at most 64 characters)"
            ),
            Self::PreviewFormulaCollision { formula, preview } => write!(
                f,
                ".velnor/release.toml: [tap] preview formula {preview:?} derived from {formula:?} collides with a stable tap formula"
            ),
            Self::PreviewCaskName { cask } => write!(
                f,
                ".velnor/release.toml: [tap] cask {cask:?} plus -preview is not a valid cask name (at most 64 characters)"
            ),
            Self::PreviewCaskCollision { cask, preview } => write!(
                f,
                ".velnor/release.toml: [tap] preview cask {preview:?} derived from {cask:?} collides with a stable tap cask"
            ),
            Self::NeedsArchiveFormat { value } => write!(
                f,
                ".velnor/release.toml: [tap] formula {value:?} needs its [[binaries]] entry to use format = \"archive\""
            ),
            Self::NeedsLinuxX64 { value } => write!(
                f,
                ".velnor/release.toml: [tap] formula {value:?} needs linux-x64 as a required platform"
            ),
            Self::InvalidAssetName { value, asset } => write!(
                f,
                ".velnor/release.toml: [tap] formula {value:?} has a linux-x64 archive name {asset:?} that is not valid for its Homebrew tag form"
            ),
            Self::InvalidSecretName { key, value } => write!(
                f,
                ".velnor/release.toml: [tap] {key} {value:?} must start with an upper-case letter or _ and contain only upper-case letters, digits and _, without the GITHUB_ prefix, and not end in PULL_TOKEN or USERNAME (those names are for [image.docker_hub_pull])"
            ),
            Self::SecretsMatch => write!(
                f,
                ".velnor/release.toml: [tap] app_id_secret and app_key_secret must differ"
            ),
            Self::NeedsAttest => write!(
                f,
                ".velnor/release.toml: [tap] needs attest = true, because the tap verifies the attestation of every asset"
            ),
            Self::NeedsTagPush => write!(
                f,
                ".velnor/release.toml: [tap] needs family_trigger = \"tag_push\", because the tap verifies the attestation against the pushed tag"
            ),
            Self::InvalidFamilyTag { value } => write!(
                f,
                ".velnor/release.toml: [tap] family_tag {value:?} must match a stable Homebrew tag form"
            ),
        }
    }
}

impl std::error::Error for TapError {}

impl From<TapError> for ReleaseError {
    fn from(error: TapError) -> Self {
        Self::Tap(error)
    }
}
