// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::RustCiConfig;
use crate::ids::RunnerLabel;
use crate::os::Os;
use crate::runner_refusal::{ForkFallback, REFUSED_FORK_RUNNER};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfHostedPools<'a> {
    pub builds: &'a RunnerLabel,
    pub credentials: &'a RunnerLabel,
    pub builds_os: Option<Os>,
}

impl RustCiConfig {
    #[must_use]
    pub fn fork_fallback(&self) -> ForkFallback {
        if self.fork_runner.as_str() == REFUSED_FORK_RUNNER {
            ForkFallback::Refused
        } else {
            ForkFallback::Hosted
        }
    }

    #[must_use]
    pub fn self_hosted_pools(&self) -> Option<SelfHostedPools<'_>> {
        (self.fork_fallback() == ForkFallback::Refused).then(|| SelfHostedPools {
            builds: &self.runner,
            credentials: self.credential_runner.as_ref().unwrap_or(&self.runner),
            builds_os: self.os,
        })
    }

    #[must_use]
    pub fn gate_declared(&self) -> bool {
        !self
            .gate_runner
            .as_str()
            .eq_ignore_ascii_case(self.runner.as_str())
    }

    #[must_use]
    pub fn gate_shares_control_runner(&self) -> bool {
        let gate = self.gate_runner.as_str();
        self.gate_declared()
            && self
                .images
                .iter()
                .filter_map(|image| image.control_runner.as_ref())
                .any(|label| label.as_str().eq_ignore_ascii_case(gate))
    }

    pub fn runner_labels(&self) -> impl Iterator<Item = &RunnerLabel> {
        self.runner_keys().map(|(_, label)| label)
    }

    pub fn runner_keys(&self) -> impl Iterator<Item = (&'static str, &RunnerLabel)> {
        [
            ("runner", Some(&self.runner)),
            ("fork_runner", Some(&self.fork_runner)),
            ("cleanup_runner", self.cleanup_runner.as_ref()),
            ("gate_runner", Some(&self.gate_runner)),
            ("credential_runner", self.credential_runner.as_ref()),
            (
                "crates_mirror.runner",
                self.crates_mirror.as_ref().map(|mirror| &mirror.runner),
            ),
            (
                "private_sources.runner",
                self.private_sources
                    .as_ref()
                    .and_then(|sources| sources.runner.as_ref()),
            ),
        ]
        .into_iter()
        .filter_map(|(key, label)| Some((key, label?)))
        .chain(self.trusted_runners.pairs().map(move |(primary, trusted)| {
            let key = if primary.as_str().eq_ignore_ascii_case(self.runner.as_str()) {
                "trusted_runner"
            } else {
                "crates_mirror.trusted_runner"
            };
            (key, trusted)
        }))
        .chain(
            self.test_groups
                .iter()
                .filter_map(|group| Some(("test_groups.runner", group.runner.as_ref()?))),
        )
        .chain(self.test_lanes.iter().filter_map(|lane| {
            let runner = lane.job.parallel()?.runner.as_ref()?;
            Some(("test_lane.runner", &runner.label))
        }))
        .chain(self.images.iter().flat_map(|image| {
            [
                ("image.control_runner", image.control_runner.as_ref()),
                ("image.publish_runner", image.publish_runner.as_ref()),
            ]
            .into_iter()
            .filter_map(|(key, label)| Some((key, label?)))
        }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckoutScope {
    Full,
    Sparse,
}
