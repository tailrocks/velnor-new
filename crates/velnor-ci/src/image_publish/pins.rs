// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;
use crate::image_candidate::json::is_hex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    pub fn parse(text: &str) -> Result<Self, CiError> {
        if is_hex(text, 40) {
            Ok(Self(text.to_owned()))
        } else {
            Err(CiError::new(
                "Revision must be 40 lowercase hexadecimal characters.",
            ))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSha256(String);

impl ArchiveSha256 {
    pub fn parse(text: &str) -> Result<Self, CiError> {
        if is_hex(text, 64) {
            Ok(Self(text.to_owned()))
        } else {
            Err(CiError::new(
                "Archive sha256 must be 64 lowercase hexadecimal characters.",
            ))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
