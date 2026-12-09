// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision(String);

impl Revision {
    pub fn parse(_text: &str) -> Result<Self, CiError> {
        Err(CiError::new("not implemented"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSha256(String);

impl ArchiveSha256 {
    pub fn parse(_text: &str) -> Result<Self, CiError> {
        Err(CiError::new("not implemented"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
