// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::RustCiConfig;
use crate::ids::RunnerLabel;

impl RustCiConfig {
    pub fn runner_labels(&self) -> impl Iterator<Item = &RunnerLabel> {
        [
            Some(&self.runner),
            Some(&self.fork_runner),
            self.cleanup_runner.as_ref(),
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
