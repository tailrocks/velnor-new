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
            Self::FormulaTooLarge { kind, formula } => write!(f, "{kind} {formula} exceeds 1 MiB"),
            Self::NoConsistentVersion {
                kind,
                formula,
                source,
            } => write!(
                f,
                "{kind} {formula} has no consistent release version for {source}"
            ),
            Self::Downgrade {
                kind,
                formula,
                existing,
                requested,
            } => write!(
                f,
                "refusing to move {kind} {formula} from {existing} back to {requested}"
            ),
            Self::SameVersionChanged {
                kind,
                formula,
                version,
            } => write!(
                f,
                "{kind} {formula} {version} would change without a new version; a release is immutable, so refusing"
            ),
            Self::ChannelChanged { kind, formula } => write!(
                f,
                "{kind} {formula} cannot change between the stable and the preview channel"
            ),
            Self::HeaderTooLong {
                kind,
                formula,
                columns,
            } => write!(
                f,
                "the generated header of {kind} {formula} is {columns} columns wide, over the 118 that brew style allows"
            ),
            _ => return None,
        })
    }
}
