// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::RunnerLabel;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostedRunners {
    labels: Vec<RunnerLabel>,
    self_hosted: Vec<RunnerLabel>,
    key_written: bool,
}

impl HostedRunners {
    /// True for an ARC or Actions Runner Controller scale-set label
    /// (`*-scale-set`, `*-scale-set-*`): those pools are self-hosted and a job
    /// on one must never be declared open to fork pull requests.
    #[must_use]
    pub fn is_self_hosted_scale_set(label: &str) -> bool {
        let lower = label.to_ascii_lowercase();
        lower.ends_with("-scale-set") || lower.contains("-scale-set-")
    }

    #[must_use]
    pub fn new(labels: Vec<RunnerLabel>) -> Self {
        Self {
            labels,
            self_hosted: Vec::new(),
            key_written: false,
        }
    }

    #[must_use]
    pub fn with_self_hosted(self, self_hosted: Vec<RunnerLabel>) -> Self {
        Self {
            self_hosted,
            ..self
        }
    }

    #[must_use]
    pub fn declares_self_hosted(&self, label: &str) -> bool {
        self.self_hosted
            .iter()
            .any(|declared| declared.as_str().eq_ignore_ascii_case(label))
    }

    /// Records that `rust-ci.toml` wrote a `hosted` key, which a `velnor-ci` before 0.1.99
    /// refuses to read.
    #[must_use]
    pub fn with_key_written(self, key_written: bool) -> Self {
        Self {
            key_written,
            ..self
        }
    }

    #[must_use]
    pub fn key_written(&self) -> bool {
        self.key_written
    }

    #[must_use]
    pub fn declares_any(&self) -> bool {
        !self.labels.is_empty()
    }

    /// True when `label` was declared hosted. GitHub matches labels without regard to case.
    #[must_use]
    pub fn contains(&self, label: &RunnerLabel) -> bool {
        self.labels
            .iter()
            .any(|hosted| hosted.as_str().eq_ignore_ascii_case(label.as_str()))
    }
}
