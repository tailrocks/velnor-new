// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::{ExclusiveLane, Reason};

impl Reason {
    pub(crate) fn fmt_test_lane(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTestLaneRoot(root) => write!(
                f,
                "test_lane names the root {root}, which is not a Cargo root of this repository; name the folder of a root's Cargo.toml, or . for the repository root"
            ),
            Self::TestLaneWithoutNextest(root) => write!(
                f,
                "test_lane names the root {root}, which runs no nextest tests; remove the lane or give the root a test the lane can run"
            ),
            Self::UnknownTestLanePackage(package) => write!(
                f,
                "test_lane.packages names {package}, which is not a package of the lane's root; name the packages that hold the lane's tests"
            ),
            Self::TestLaneFeatureConflict { first, second } => write!(
                f,
                "test_lane sets {first} together with {second}, which select features in conflicting ways; keep one of them: all_features selects every feature and no_default_features drops the default ones, so the two cannot be combined with each other or with a features list"
            ),
            Self::ExclusiveLane(ExclusiveLane::FeatureFlag(key)) => write!(
                f,
                "test_lane sets exclusive = true together with {key} = true, so the lane would take tests that exist only under that flag out of the default runs that need them; drop exclusive, or select the features with a features list, where the lane guard fails the job for a test of the default build that matches the filter and does not exist with those features"
            ),
            Self::ExclusiveLane(ExclusiveLane::InlineJob) => f.write_str(
                "test_lane.exclusive = true needs job = \"parallel\": an inline lane has no job of its own, so a package it takes entirely would list tests that no job reports as run; set job = \"parallel\" or drop exclusive",
            ),
            Self::ExclusiveLane(ExclusiveLane::TakesGroup(group)) => write!(
                f,
                "the exclusive test_lane takes every test of the test_groups entry {group}, which has the same filter; drop the entry or narrow the lane's filter"
            ),
            Self::ExclusiveLane(ExclusiveLane::OsMismatch { lane, lane_os, root_os }) => write!(
                f,
                "the exclusive test_lane {lane} has test_lane.os = {lane_os} but its root's os is {root_os}; the lane guard lists tests only on the lane's platform, so a test that exists only on the root's platform would run in no job; run the lane on {root_os}, or drop exclusive"
            ),
            Self::ExclusiveLane(ExclusiveLane::OsUndetermined { key, lane }) => write!(
                f,
                "the exclusive test_lane {lane} needs a known operating system on both sides, and {key} is not known: set {key} to \"linux\", \"macos\" or \"windows\", because the runner label does not name one"
            ),
            Self::UnknownWorkspaceFeature { root, feature } => write!(
                f,
                "workspace_features names {feature}, which is not a key of the [features] table of any package of the root {root}, so cargo could refuse the workspace-wide commands of that root; a name must be a plain feature name that a package of every root defines under [features] (an optional dependency counts only once a [features] entry names it)"
            ),
            Self::TestLaneDuplicatesWorkspaceFeatures { features } => write!(
                f,
                "a test_lane builds with {features}, which workspace_features already turns on for the whole workspace, so the lane would compile the workspace a second time on the root runner; delete the lane, or make it exclusive = true with job = \"parallel\" and a runner different from the root runner so it compiles on another machine"
            ),
            Self::GatedHarnessWithWorkspaceFeatures { package, target } => write!(
                f,
                "workspace_features is set, but the harness = false target {target} of {package} has required-features, and the generator cannot tell whether cargo builds it with those features; remove workspace_features and keep a [[test_lane]] for this repository"
            ),
            _ => Ok(()),
        }
    }
}
