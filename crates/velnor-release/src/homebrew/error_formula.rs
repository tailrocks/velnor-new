// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::HomebrewError;

impl HomebrewError {
    pub(super) fn fmt_formula(&self, f: &mut fmt::Formatter<'_>) -> Option<fmt::Result> {
        Some(match self {
            Self::MissingMetadata { field, manifest } => {
                write!(f, "{field} is missing from {manifest} at the tag")
            }
            Self::MalformedManifest { manifest } => {
                write!(f, "{manifest} at the tag is not valid TOML")
            }
            Self::UnsupportedLicense { license } => write!(
                f,
                "license {license:?} is not one SPDX id or ids joined by one kind of OR or AND"
            ),
            Self::InvalidDescription { formula } => write!(
                f,
                "description of {formula} must be 1 to 80 characters after the trailing full stop is removed"
            ),
            Self::ControlCharacter => f.write_str("a formula string holds a control character"),
            Self::FormulaTooLarge { formula } => write!(f, "formula {formula} exceeds 1 MiB"),
            Self::NoConsistentVersion { formula, source } => write!(
                f,
                "formula {formula} has no consistent release version for {source}"
            ),
            Self::Downgrade {
                formula,
                existing,
                requested,
            } => write!(
                f,
                "refusing to move formula {formula} from {existing} back to {requested}"
            ),
            Self::SameVersionChanged { formula, version } => write!(
                f,
                "formula {formula} {version} would change without a new version; a release is immutable, so refusing"
            ),
            Self::ChannelNotSupported { formula } => write!(
                f,
                "formula {formula} uses channel preview, which velnor-ci homebrew update cannot update yet"
            ),
            Self::HeaderTooLong { formula, columns } => write!(
                f,
                "the generated header of {formula} is {columns} columns wide, over the 118 that brew style allows"
            ),
            _ => return None,
        })
    }
}
