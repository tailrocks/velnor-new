// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CratesMirror, HostedRunners, MisePlatform, ReleaseRunners, RunnerLabel, TestGroup, TestLane,
    TrustedRunners, looks_github_hosted,
};

use crate::config_fork::{PoolKeys, Pools, expression_safe};
use crate::config_mirror::RawCratesMirror;
use crate::error::Reason;

pub(crate) struct Fixed<'a> {
    runner: &'a RunnerLabel,
    fork_runner: &'a RunnerLabel,
    gate_runner: &'a RunnerLabel,
    hosted_runners: &'a HostedRunners,
    mirror_runner: Option<&'a RunnerLabel>,
    cleanup_runner: Option<&'a RunnerLabel>,
    groups: &'a [TestGroup],
    lanes: &'a [TestLane],
}

pub(crate) struct Declared<'a> {
    pub(crate) runner: &'a RunnerLabel,
    pub(crate) explicit_runner: bool,
    pub(crate) hosted: Option<bool>,
    pub(crate) pools: PoolKeys,
    pub(crate) trusted_runner: Option<String>,
    pub(crate) labels: (Option<String>, Option<crate::config_gate::RawGate>),
    pub(crate) crates_mirror: Option<RawCratesMirror>,
    pub(crate) test_groups: &'a [TestGroup],
    pub(crate) test_lanes: &'a [TestLane],
    pub(crate) runners: ReleaseRunners,
}

pub(crate) struct Runners {
    pub(crate) crates_mirror: Option<CratesMirror>,
    pub(crate) hosted: HostedRunners,
    pub(crate) fork: RunnerLabel,
    pub(crate) credential: Option<RunnerLabel>,
    pub(crate) gate: RunnerLabel,
    pub(crate) cleanup: Option<RunnerLabel>,
    pub(crate) trusted: TrustedRunners,
}

impl Declared<'_> {
    pub(crate) fn resolve(self) -> Result<Runners, Reason> {
        let cleanup = crate::config_runner::cleanup(self.labels.0)?;
        let mirror_key = self
            .crates_mirror
            .as_ref()
            .and_then(|mirror| mirror.trusted_runner.clone());
        let crates_mirror = crate::config_mirror::optional(self.crates_mirror)?;
        let hosted_key = self.hosted.is_some()
            || self.test_groups.iter().any(|group| group.hosted.is_some())
            || self.test_lanes.iter().any(|lane| {
                lane.job.parallel().is_some_and(|job| {
                    job.runner
                        .as_ref()
                        .is_some_and(|runner| runner.hosted.is_some())
                })
            });
        let hosted_runners = crate::config_hosting::resolve(
            (
                self.runner,
                self.hosted.or((!self.explicit_runner).then_some(true)),
            ),
            crates_mirror.as_ref(),
            (self.test_groups, self.test_lanes),
        )?;
        let pools = self
            .pools
            .resolve(self.runner, &hosted_runners, self.runners)?;
        let code = code_labels(
            self.runner,
            &pools,
            cleanup.as_ref(),
            crates_mirror.as_ref(),
            (self.test_groups, self.test_lanes),
        );
        let gate = crate::config_gate::resolve(
            self.labels.1,
            &crate::config_gate::Facts {
                runner: self.runner,
                hosted: &hosted_runners,
                hosted_key: self.hosted,
                code,
            },
        )?;
        let trusted_runners = resolve(
            (self.trusted_runner, mirror_key),
            (self.runner, &pools.fork, &hosted_runners),
            crates_mirror.as_ref(),
            (self.test_groups, self.test_lanes),
            cleanup.as_ref(),
            &gate,
        )?;
        Ok(Runners {
            crates_mirror,
            hosted: hosted_runners.with_key_written(hosted_key),
            fork: pools.fork,
            credential: pools.credential,
            gate,
            cleanup,
            trusted: trusted_runners,
        })
    }
}

fn lock_platform(label: &RunnerLabel) -> Option<String> {
    MisePlatform::runner(label.as_str()).map(MisePlatform::lock_key)
}

fn same(left: &RunnerLabel, right: &RunnerLabel) -> bool {
    left.as_str().eq_ignore_ascii_case(right.as_str())
}

fn label(
    key: &'static str,
    configured: &str,
    primary: &RunnerLabel,
    fixed: &Fixed<'_>,
) -> Result<RunnerLabel, Reason> {
    let invalid = || Reason::InvalidValue {
        key,
        value: configured.to_owned(),
    };
    let trusted = RunnerLabel::new(configured.to_owned()).map_err(|_| invalid())?;
    let distinct = [
        Some(fixed.runner),
        Some(fixed.fork_runner),
        Some(fixed.gate_runner),
        fixed.mirror_runner,
        fixed.cleanup_runner,
    ]
    .into_iter()
    .flatten()
    .chain(
        fixed
            .groups
            .iter()
            .filter_map(|group| group.runner.as_ref()),
    )
    .chain(fixed.lanes.iter().filter_map(|lane| {
        lane.job
            .parallel()
            .and_then(|job| job.runner.as_ref())
            .map(|runner| &runner.label)
    }))
    .all(|other| !same(&trusted, other));
    let acceptable = expression_safe(&trusted)
        && !looks_github_hosted(trusted.as_str())
        && !fixed.hosted_runners.contains(primary)
        && distinct
        && lock_platform(&trusted) == lock_platform(primary);
    if acceptable {
        Ok(trusted)
    } else {
        Err(invalid())
    }
}

pub(crate) fn resolve(
    keys: (Option<String>, Option<String>),
    runners: (&RunnerLabel, &RunnerLabel, &HostedRunners),
    mirror: Option<&CratesMirror>,
    (groups, lanes): (&[TestGroup], &[TestLane]),
    cleanup_runner: Option<&RunnerLabel>,
    gate_runner: &RunnerLabel,
) -> Result<TrustedRunners, Reason> {
    let (trusted_runner, mirror_trusted_runner) = keys;
    let (runner, fork_runner, hosted_runners) = runners;
    let fixed = Fixed {
        runner,
        gate_runner,
        fork_runner,
        hosted_runners,
        mirror_runner: mirror.map(|mirror| &mirror.runner),
        cleanup_runner,
        groups,
        lanes,
    };
    let top = trusted_runner
        .as_deref()
        .map(|configured| label("trusted_runner", configured, runner, &fixed))
        .transpose()?;
    let mut pairs: Vec<(RunnerLabel, RunnerLabel)> = top
        .iter()
        .map(|trusted| (runner.clone(), trusted.clone()))
        .collect();
    let Some(mirror_runner) = fixed.mirror_runner else {
        return Ok(TrustedRunners::new(pairs));
    };
    let own = mirror_trusted_runner
        .as_deref()
        .map(|configured| {
            label(
                "crates_mirror.trusted_runner",
                configured,
                mirror_runner,
                &fixed,
            )
        })
        .transpose()?;
    let shares_runner = same(mirror_runner, runner);
    let effective = own.or_else(|| shares_runner.then(|| top.clone()).flatten());
    let agrees = match (&effective, &top) {
        (Some(left), Some(right)) => same(left, right),
        (None, None) => true,
        _ => false,
    };
    if shares_runner && !agrees {
        return Err(Reason::InvalidValue {
            key: "crates_mirror.trusted_runner",
            value: mirror_trusted_runner.unwrap_or_default(),
        });
    }
    if let (false, Some(trusted)) = (shares_runner, effective) {
        pairs.push((mirror_runner.clone(), trusted));
    }
    Ok(TrustedRunners::new(pairs))
}

fn code_labels<'a>(
    runner: &'a RunnerLabel,
    pools: &'a Pools,
    cleanup: Option<&'a RunnerLabel>,
    mirror: Option<&'a CratesMirror>,
    (groups, lanes): (&'a [TestGroup], &'a [TestLane]),
) -> Vec<(&'static str, &'a RunnerLabel)> {
    let mut code = vec![("runner", runner), ("fork_runner", &pools.fork)];
    code.extend(cleanup.map(|label| ("cleanup_runner", label)));
    code.extend(
        pools
            .credential
            .as_ref()
            .map(|label| ("credential_runner", label)),
    );
    code.extend(mirror.map(|mirror| ("crates_mirror.runner", &mirror.runner)));
    code.extend(
        groups
            .iter()
            .filter_map(|group| Some(("test_groups.runner", group.runner.as_ref()?))),
    );
    code.extend(lanes.iter().filter_map(|lane| {
        let runner = lane.job.parallel()?.runner.as_ref()?;
        Some(("test_lane.runner", &runner.label))
    }));
    code
}
