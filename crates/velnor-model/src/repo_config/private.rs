// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Private and mirror source declarations of `.velnor/rust-ci.toml`.

use crate::ids::RunnerLabel;
use crate::runner_refusal::RUNNER_X64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CratesMirror {
    pub runner: RunnerLabel,
    pub registry: String,
    pub cainfo: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateSources {
    pub app_id: String,
    pub private_key: String,
    pub environment: Option<String>,
    pub signing_public_key: Option<String>,
    pub owner: String,
    pub repositories: Vec<String>,
    pub runner: Option<RunnerLabel>,
    pub hold: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivateHandoff<'a> {
    pub environment: &'a str,
    pub signing_public_key: &'a str,
}

impl PrivateSources {
    #[must_use]
    pub fn handoff(&self) -> Option<PrivateHandoff<'_>> {
        Some(PrivateHandoff {
            environment: self.environment.as_deref()?,
            signing_public_key: self.signing_public_key.as_deref()?,
        })
    }

    #[must_use]
    pub fn producer_runner(&self) -> RunnerLabel {
        self.runner
            .clone()
            .unwrap_or(RunnerLabel::from_static(RUNNER_X64))
    }

    #[must_use]
    pub fn requires_hosted_default_runner(&self) -> bool {
        self.handoff().is_some() && self.runner.is_none()
    }
}
