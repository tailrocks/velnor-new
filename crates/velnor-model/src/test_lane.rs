// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::{PackageName, RepoPath, RunnerLabel};
use crate::os::Os;
use crate::repo_config::LaneFeatures;
use crate::test_group::TestNeed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestLane {
    pub root: Option<RepoPath>,
    pub features: LaneFeatures,
    pub scope: LaneScope,
    pub lint: bool,
    pub doc: bool,
    pub packages: Vec<PackageName>,
    pub job: LaneJob,
    pub os: Option<Os>,
    /// The `timeout_minutes` key: the time limit of the lane's own job, or of the root's test job
    /// that runs an inline lane. `None` keeps the root's limit.
    pub timeout_minutes: Option<u16>,
    pub written: LaneKeysWritten,
}

/// Which optional keys of a `[[test_lane]]` table were written, whatever their values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LaneKeysWritten {
    pub job: bool,
    pub feature_flags: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LaneScope {
    #[default]
    Whole,
    Rerun(String),
    Exclusive(String),
}

impl LaneScope {
    #[must_use]
    pub fn filter(&self) -> Option<&str> {
        match self {
            Self::Whole => None,
            Self::Rerun(filter) | Self::Exclusive(filter) => Some(filter),
        }
    }
}

pub const APART_LANE_HELPER: (u64, u64, u64) = (0, 1, 120);
pub const APART_WASTE_HELPER: (u64, u64, u64) = (0, 1, 123);

impl TestLane {
    #[must_use]
    pub fn runs_apart(&self) -> bool {
        matches!(self.scope, LaneScope::Exclusive(_))
            && self
                .job
                .parallel()
                .is_some_and(|parallel| parallel.runner.is_some())
    }

    #[must_use]
    pub fn runs_apart_from(&self, root_runner: &RunnerLabel) -> bool {
        matches!(self.scope, LaneScope::Exclusive(_))
            && self.job.parallel().is_some_and(|parallel| {
                parallel.runner.as_ref().is_some_and(|runner| {
                    !runner
                        .label
                        .as_str()
                        .eq_ignore_ascii_case(root_runner.as_str())
                })
            })
    }

    #[must_use]
    pub fn builds_only(&self, workspace: &LaneFeatures) -> bool {
        let features = &self.features;
        !features.names.is_empty()
            && !features.all
            && !features.no_default
            && features
                .names
                .iter()
                .all(|name| workspace.names.contains(name))
    }

    #[must_use]
    pub fn exclusion(&self) -> Option<String> {
        let LaneScope::Exclusive(filter) = &self.scope else {
            return None;
        };
        let packages: Vec<String> = self
            .packages
            .iter()
            .map(|package| format!("package(={package})"))
            .collect();
        Some(format!("({filter}) and ({})", packages.join(" or ")))
    }

    #[must_use]
    pub fn selection(&self) -> Option<String> {
        self.exclusion()
            .or_else(|| self.scope.filter().map(str::to_owned))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LaneJob {
    #[default]
    Inline,
    Parallel(ParallelLane),
}

impl LaneJob {
    #[must_use]
    pub fn parallel(&self) -> Option<&ParallelLane> {
        match self {
            Self::Inline => None,
            Self::Parallel(lane) => Some(lane),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParallelLane {
    pub runner: Option<LaneRunner>,
    pub needs: Vec<TestNeed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneRunner {
    pub label: RunnerLabel,
    pub hosted: Option<bool>,
}
