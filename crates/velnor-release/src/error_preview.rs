// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::ReleaseError;
use crate::preview::PreviewError;

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(".velnor/release.toml: [preview] ")?;
        match self {
            Self::NeedsAttest => f.write_str(
                "needs attest = true, because the tap verifies the attestation of every asset",
            ),
            Self::Keep { value } => {
                write!(f, "keep {value} must be an integer from 1 to 100")
            }
            Self::BinaryKey { package, what } => {
                write!(f, "cannot be combined with {what} on binary {package}")
            }
            Self::ChecksumsFile => f.write_str("cannot be combined with checksums_file"),
            Self::Checks => f.write_str("cannot be combined with [[checks]]"),
        }
    }
}

impl From<PreviewError> for ReleaseError {
    fn from(error: PreviewError) -> Self {
        Self::Preview(error)
    }
}
