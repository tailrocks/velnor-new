// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::RustCiConfig;
use crate::ids::RunnerLabel;
use crate::runner_refusal::{ForkFallback, REFUSED_FORK_RUNNER};

/// The labels of a repository that sets `self_hosted_only`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelfHostedPools<'a> {
    pub builds: &'a RunnerLabel,
    pub credentials: &'a RunnerLabel,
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
        })
    }

    pub fn runner_labels(&self) -> impl Iterator<Item = &RunnerLabel> {
        [
            Some(&self.runner),
            Some(&self.fork_runner),
            self.cleanup_runner.as_ref(),
            self.credential_runner.as_ref(),
            self.crates_mirror.as_ref().map(|mirror| &mirror.runner),
            self.private_sources
                .as_ref()
                .and_then(|sources| sources.runner.as_ref()),
        ]
        .into_iter()
        .flatten()
        .chain(self.trusted_runners.labels())
        .chain(
            self.test_groups
                .iter()
                .filter_map(|group| group.runner.as_ref()),
        )
        .chain(self.test_lanes.iter().filter_map(|lane| {
            lane.job
                .parallel()
                .and_then(|job| job.runner.as_ref())
                .map(|runner| &runner.label)
        }))
        .chain(self.images.iter().flat_map(|image| {
            [image.control_runner.as_ref(), image.publish_runner.as_ref()]
                .into_iter()
                .flatten()
        }))
    }
}
