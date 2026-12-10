// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CratesMirror, HostedRunners, MisePlatform, ReleaseRunners, RunnerLabel, TestGroup, TestLane,
    TrustedRunners, looks_github_hosted,
};

use crate::config_fork::{PoolKeys, expression_safe};
use crate::config_mirror::RawCratesMirror;
use crate::error::Reason;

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
        let gate = crate::config_gate::resolve(self.labels.1, self.runner)?;
        let trusted_runners = resolve(
            (self.trusted_runner, mirror_key),
            self.runner,
            &hosted_runners,
            crates_mirror.as_ref(),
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
    hosted_runners: &HostedRunners,
) -> Result<RunnerLabel, Reason> {
    let invalid = || Reason::InvalidValue {
        key,
        value: configured.to_owned(),
    };
    let trusted = RunnerLabel::new(configured.to_owned()).map_err(|_| invalid())?;
    let acceptable = expression_safe(&trusted)
        && !looks_github_hosted(trusted.as_str())
        && !hosted_runners.contains(primary)
        && lock_platform(&trusted) == lock_platform(primary);
    if acceptable {
        Ok(trusted)
    } else {
        Err(invalid())
    }
}

pub(crate) fn resolve(
    keys: (Option<String>, Option<String>),
    runner: &RunnerLabel,
    hosted_runners: &HostedRunners,
    mirror: Option<&CratesMirror>,
) -> Result<TrustedRunners, Reason> {
    let (trusted_runner, mirror_trusted_runner) = keys;
    let top = trusted_runner
        .as_deref()
        .map(|configured| label("trusted_runner", configured, runner, hosted_runners))
        .transpose()?;
    let mut pairs: Vec<(RunnerLabel, RunnerLabel)> = top
        .iter()
        .map(|trusted| (runner.clone(), trusted.clone()))
        .collect();
    let Some(mirror_runner) = mirror.map(|mirror| &mirror.runner) else {
        return Ok(TrustedRunners::new(pairs));
    };
    let own = mirror_trusted_runner
        .as_deref()
        .map(|configured| {
            label(
                "crates_mirror.trusted_runner",
                configured,
                mirror_runner,
                hosted_runners,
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

pub(crate) struct RawRunnerKeys {
    pub(crate) explicit_runner: bool,
    pub(crate) hosted: Option<bool>,
    pub(crate) trusted_runner: Option<String>,
    pub(crate) cleanup_runner: Option<String>,
    pub(crate) gate_runner: Option<crate::config_gate::RawGate>,
    pub(crate) crates_mirror: Option<RawCratesMirror>,
}

pub(crate) fn resolve_declared(
    keys: RawRunnerKeys,
    runner: &RunnerLabel,
    pools: PoolKeys,
    runners: ReleaseRunners,
    (test_groups, test_lanes): (&[TestGroup], &[TestLane]),
) -> Result<Runners, Reason> {
    Declared {
        runner,
        explicit_runner: keys.explicit_runner,
        hosted: keys.hosted,
        pools,
        trusted_runner: keys.trusted_runner,
        labels: (keys.cleanup_runner, keys.gate_runner),
        crates_mirror: keys.crates_mirror,
        test_groups,
        test_lanes,
        runners,
    }
    .resolve()
}
