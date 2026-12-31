// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    HelperCommand, Job, JobId, PreflightCommand, RepoFacts, RepoPath, Step, StepKind,
};

use crate::plan::{CHECKOUT_DEPTH, head, job, quick, step};
use crate::plan_tools::{mirror_step_on, tools_restore};

pub(crate) const PREFLIGHT_JOB: JobId = JobId::from_static("rust-preflight");

/// A tracked marker file enables the generated Stage 0 job. It is read by the
/// generator only, so a helper that predates the job keeps parsing the rest of
/// `.velnor/`.
pub(crate) const CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/preflight.toml");

const TIMEOUT_MINUTES: u16 = 10;

/// The single Stage 0 job: metadata, formatting and the lockfile check run
/// before any work job starts, so a failure allocates no build pod. The inputs
/// audit still needs the dep-info files a build writes and stays in the work
/// job that builds them.
pub(crate) fn preflight_job(facts: &RepoFacts) -> Job {
    let runner = &facts.config.runner;
    let mut steps = head(
        facts,
        CHECKOUT_DEPTH,
        crate::sparse::paths(facts, &facts.rust_roots),
    );
    steps.extend(tools_restore(facts, None));
    if !facts.tools.tools.is_empty() {
        let mut only = vec!["rust"];
        if facts.tools.tools.contains_key("mr-boxington") {
            only.push("mr-boxington");
        }
        steps.push(step(StepKind::InstallTools {
            only: Some(only.join(" ")),
        }));
    }
    steps.extend(mirror_step_on(facts, runner));
    if facts
        .toolchain
        .as_ref()
        .is_none_or(|toolchain| toolchain.path.is_none())
    {
        steps.push(step(StepKind::RustComponents(vec!["rustfmt".to_owned()])));
    }
    for root in &facts.rust_roots {
        let directory = root.manifest.parent();
        steps.extend([
            Step {
                directory: directory.clone(),
                ..step(StepKind::Helper(HelperCommand::CheckMetadata))
            },
            Step {
                directory: directory.clone(),
                ..step(StepKind::Preflight(PreflightCommand::Format))
            },
            Step {
                directory,
                ..step(StepKind::Preflight(PreflightCommand::Locked))
            },
        ]);
    }
    Job {
        comment: Some("Stage 0: fail-fast checks run in one job before every work job".to_owned()),
        needs: Vec::new(),
        pr: quick(facts),
        timeout_minutes: facts.config.timeout_minutes.min(TIMEOUT_MINUTES),
        steps,
        ..job(facts, PREFLIGHT_JOB)
    }
}

/// Every work job waits for the pre-flight job.
pub(crate) fn attach(jobs: &mut [Job]) {
    for job in jobs {
        if job.id != PREFLIGHT_JOB && !job.needs.contains(&PREFLIGHT_JOB) {
            job.needs.insert(0, PREFLIGHT_JOB.clone());
        }
    }
}
