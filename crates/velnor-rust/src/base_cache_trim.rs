// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    Access, CacheKey, DELTA_SWEEP_HELPER, HelperRelease, Job, JobId, MisePlatform, PermissionScope,
    Permissions, PrRun, RepoFacts, RunnerLabel, RustCiConfig, Step, StepKind, SweepScope,
    TrimFamily, When, names_known_github_runner,
};

use crate::base_cache::has_saving_helper;
use crate::plan::{gate_job, job, step};

const TRIM_JOB: JobId = JobId::from_static("rust-trim");
const CLOSED_JOB: JobId = JobId::from_static("rust-trim-closed");
const CLOSED_TIMEOUT_MINUTES: u16 = 5;

// helper-gate: first in tools-v0.1.112 via 81eb49accb
const PRIVATE_PURGE_HELPER: (u64, u64, u64) = (0, 1, 112);

pub(crate) fn standalone_job(facts: &RepoFacts) -> Option<Job> {
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(PRIVATE_PURGE_HELPER))
        .then(|| trim_job(facts, &[]))
        .flatten()
}

pub(crate) fn trim_job(facts: &RepoFacts, jobs: &[Job]) -> Option<Job> {
    let release = facts.helper.as_ref().filter(|_| has_saving_helper(facts))?;
    let trims: Vec<Step> = jobs.iter().flat_map(lane_trims).collect();
    let needs: Vec<JobId> = jobs
        .iter()
        .filter(|job| {
            job.steps
                .iter()
                .any(|step| matches!(step.kind, StepKind::CacheSave(_)))
        })
        .map(|job| job.id.clone())
        .collect();
    let uploads: Vec<(JobId, TrimFamily)> = jobs.iter().flat_map(lane_uploads).collect();
    let verifies = uploads.iter().map(|(lane, family)| {
        step(StepKind::CacheVerify {
            lane: lane.clone(),
            family: *family,
        })
    });
    let result = (!uploads.is_empty()).then(|| step(StepKind::CacheResult(uploads.clone())));
    let sweeping = sweeps(facts, jobs);
    let sweep = sweeping.then(|| step(StepKind::CacheSweep(SweepScope::AllPullRequests)));
    let budget = Step {
        when: if sweeping {
            When::Always
        } else {
            When::Success
        },
        ..step(StepKind::CacheBudget(facts.config.cache_budget_bytes))
    };
    let purge = release
        .version()
        .at_least(PRIVATE_PURGE_HELPER)
        .then(|| Step {
            when: When::Finalizer,
            ..step(StepKind::CachePurgePrivate)
        });
    let steps = std::iter::once(step(StepKind::InstallHelper(release.clone())))
        .chain(trims)
        .chain(verifies)
        .chain(result)
        .chain(sweep)
        .chain([budget])
        .chain(purge)
        .collect();
    Some(Job {
        name: Some("Cache maintenance".to_owned()),
        needs,
        when: When::SaveBase,
        pr: crate::plan::quick(facts),
        permissions: Permissions(BTreeMap::from([
            (PermissionScope::Actions, Access::Write),
            (PermissionScope::PullRequests, Access::Read),
        ])),
        steps,
        ..gate_job(facts, TRIM_JOB)
    })
}

fn is_decide(step: &Step) -> bool {
    matches!(step.kind, StepKind::CacheDecide { .. })
}

fn lane_trims(lane: &Job) -> Vec<Step> {
    lane_uploads(lane)
        .into_iter()
        .map(|(lane, family)| step(StepKind::CacheTrim { lane, family }))
        .collect()
}

fn lane_uploads(lane: &Job) -> Vec<(JobId, TrimFamily)> {
    let saves_sources = lane
        .steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::CacheSave(CacheKey::Sources { .. })));
    lane.steps
        .iter()
        .any(is_decide)
        .then(|| (lane.id.clone(), TrimFamily::Target))
        .into_iter()
        .chain(saves_sources.then(|| (lane.id.clone(), TrimFamily::Sources)))
        .collect()
}

fn sweeps(facts: &RepoFacts, jobs: &[Job]) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(DELTA_SWEEP_HELPER))
        && jobs
            .iter()
            .flat_map(|job| &job.steps)
            .any(|step| matches!(step.kind, StepKind::CacheSave(CacheKey::Delta { .. })))
}

pub(crate) fn closed_job(facts: &RepoFacts, jobs: &[Job]) -> Option<Job> {
    let release = facts.helper.as_ref().filter(|_| sweeps(facts, jobs))?;
    Some(Job {
        name: Some("Delete the deltas of a closed pull request".to_owned()),
        runs_on: closed_runner(&facts.config, release)?.clone(),
        when: When::ClosedPullRequest,
        pr: PrRun::Always,
        timeout_minutes: CLOSED_TIMEOUT_MINUTES,
        permissions: Permissions(BTreeMap::from([
            (PermissionScope::Actions, Access::Write),
            (PermissionScope::PullRequests, Access::Read),
        ])),
        steps: vec![
            step(StepKind::InstallHelper(release.clone())),
            step(StepKind::CacheSweep(SweepScope::ClosedPullRequest)),
        ],
        ..job(facts, CLOSED_JOB)
    })
}

fn closed_runner<'a>(config: &'a RustCiConfig, release: &HelperRelease) -> Option<&'a RunnerLabel> {
    if config.gate_declared() {
        return Some(&config.gate_runner);
    }
    config
        .cleanup_runner
        .as_ref()
        .into_iter()
        .chain([&config.runner])
        .find(|label| {
            let label = label.as_str();
            names_known_github_runner(label)
                && !config.hosted_runners.declares_self_hosted(label)
                && MisePlatform::runner(label).is_some_and(|platform| {
                    let key = platform.lock_key();
                    release.digests().keys().any(|pinned| {
                        pinned.file_suffix() == key
                            && release.launcher_digests().contains_key(pinned)
                    })
                })
        })
}
