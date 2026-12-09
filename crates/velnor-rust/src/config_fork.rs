// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    HostedRunners, JobAuthorityRouting, MisePlatform, REFUSED_FORK_RUNNER, ReleaseRunners,
    RunnerArch, RunnerLabel, looks_github_hosted,
};

use crate::config_ci::RawCi;
use crate::config_hosting::HostingError;
use crate::error::Reason;

fn lock_platform(runner: &RunnerLabel) -> Option<String> {
    MisePlatform::runner(runner.as_str()).map(MisePlatform::lock_key)
}

pub(crate) struct ForkKeys {
    fork_runner: Option<String>,
    self_hosted_only: bool,
    routing: JobAuthorityRouting,
}

impl ForkKeys {
    pub(crate) fn new(
        fork_runner: Option<String>,
        self_hosted_only: Option<bool>,
        ci: Option<&RawCi>,
    ) -> Self {
        Self {
            fork_runner,
            self_hosted_only: self_hosted_only.unwrap_or(false),
            routing: crate::config_ci::job_authority_routing(ci),
        }
    }

    pub(crate) fn resolve(
        self,
        runner: &RunnerLabel,
        hosted_runners: &HostedRunners,
        runners: ReleaseRunners,
    ) -> Result<RunnerLabel, Reason> {
        if self.self_hosted_only {
            refused(
                self.fork_runner.as_deref(),
                runner,
                hosted_runners,
                self.routing,
            )
        } else {
            fork_runner(self.fork_runner, runner, runners)
        }
    }
}

fn fork_runner(
    configured: Option<String>,
    runner: &RunnerLabel,
    runners: ReleaseRunners,
) -> Result<RunnerLabel, Reason> {
    let platform = lock_platform(runner);
    let Some(label) = configured else {
        return Ok(match platform.as_deref() {
            Some("linux-arm64") => RunnerLabel::fallback(runners, RunnerArch::Arm64),
            Some("macos-arm64") => RunnerLabel::from_static("macos-15"),
            _ => RunnerLabel::fallback(runners, RunnerArch::X64),
        });
    };
    let invalid = || Reason::InvalidValue {
        key: "fork_runner",
        value: label.clone(),
    };
    let fork = RunnerLabel::new(label.clone()).map_err(|_| invalid())?;
    let compatible = match platform {
        Some(primary) => lock_platform(&fork).as_ref() == Some(&primary),
        None => lock_platform(&fork).as_deref() == Some("linux-x64"),
    };
    if looks_github_hosted(fork.as_str()) && compatible {
        Ok(fork)
    } else {
        Err(invalid())
    }
}

fn refused(
    fork_runner: Option<&str>,
    runner: &RunnerLabel,
    hosted_runners: &HostedRunners,
    routing: JobAuthorityRouting,
) -> Result<RunnerLabel, Reason> {
    let refuse = |why| Err(Reason::Hosting(HostingError::SelfHostedOnly(why)));
    if fork_runner.is_some() {
        return refuse("replaces the hosted fork fallback, so remove `fork_runner`");
    }
    if hosted_runners.contains(runner) || looks_github_hosted(runner.as_str()) {
        return refuse(
            "needs `runner` to name a self-hosted label that is not spelled like a GitHub-hosted one",
        );
    }
    if routing == JobAuthorityRouting::On {
        return refuse(
            "cannot be combined with `[ci] route_by_job_authority`, which moves jobs to `fork_runner`",
        );
    }
    Ok(RunnerLabel::from_static(REFUSED_FORK_RUNNER))
}

pub(crate) fn expression_safe(runner: &RunnerLabel) -> bool {
    runner
        .as_str()
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
