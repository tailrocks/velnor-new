// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ReleaseRunners, RunnerLabel};

use crate::config_mirror::RawCratesMirror;
use crate::error::Reason;

pub(super) struct RawRunners {
    pub(super) runner: Option<String>,
    pub(super) cleanup_runner: Option<String>,
    pub(super) hosted: Option<bool>,
    pub(super) fork_runner: Option<String>,
    pub(super) trusted_runner: Option<String>,
    pub(super) crates_mirror: Option<RawCratesMirror>,
}

pub(super) fn parse(
    raw: RawRunners,
    default: RunnerLabel,
    test_groups: &[velnor_model::TestGroup],
    test_lanes: &[velnor_model::TestLane],
    runners: ReleaseRunners,
) -> Result<
    (
        RunnerLabel,
        Option<RunnerLabel>,
        crate::config_trusted::Runners,
    ),
    Reason,
> {
    let runner = super::runner(raw.runner.clone(), default)?;
    let cleanup_runner = crate::config_runner::cleanup(raw.cleanup_runner)?;
    let runners = crate::config_trusted::Declared {
        runner: &runner,
        explicit_runner: raw.runner.is_some(),
        hosted: raw.hosted,
        fork_runner: raw.fork_runner,
        trusted_runner: raw.trusted_runner,
        cleanup_runner: cleanup_runner.as_ref(),
        crates_mirror: raw.crates_mirror,
        test_groups,
        test_lanes,
        runners,
    }
    .resolve()?;
    Ok((runner, cleanup_runner, runners))
}
