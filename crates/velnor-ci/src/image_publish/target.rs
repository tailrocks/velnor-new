// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::digest::Digest;
use crate::error::CiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    Ghcr,
    DockerHub,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: Host,
    pub repository: Repository,
}

impl Target {
    pub fn parse(_text: &str) -> Result<Self, CiError> {
        Err(CiError::new("not implemented"))
    }

    #[must_use]
    pub fn job_image() -> Self {
        Self {
            host: Host::Ghcr,
            repository: Repository(String::new()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag(String);

impl Tag {
    pub fn parse(_text: &str) -> Result<Self, CiError> {
        Err(CiError::new("not implemented"))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Reference<'a> {
    Digest(&'a Digest),
    Tag(&'a Tag),
}
