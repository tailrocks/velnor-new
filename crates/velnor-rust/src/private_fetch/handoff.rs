// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    Access, CacheKey, HandoffStep, Job, JobId, PRIVATE_SOURCES_JOB, PermissionScope, Permissions,
    PrivateHandoff, PrivateProducer, RUNNER_X64, RepoFacts, RunnerLabel, SetupOrder, Step,
    StepKind, When,
};

use crate::lane::PLAN_JOB;
use crate::plan::{CHECKOUT_DEPTH, head, job, step};

pub(crate) fn consumer_kinds(
    job: &JobId,
    handoff: PrivateHandoff<'_>,
    fetch: StepKind,
) -> Vec<StepKind> {
    vec![
        StepKind::Handoff(HandoffStep::Keygen),
        StepKind::Handoff(HandoffStep::Key),
        StepKind::Handoff(HandoffStep::Open {
            job_key: job.clone(),
            signing_public_key: handoff.signing_public_key.to_owned(),
            assets: Vec::new(),
        }),
        fetch,
    ]
}

pub(crate) fn insert_producer(facts: &RepoFacts, jobs: &mut Vec<Job>) {
    let Some(sources) = facts
        .config
        .private_sources
        .as_ref()
        .filter(|sources| sources.handoff().is_some())
    else {
        return;
    };
    let recipients: Vec<JobId> = jobs
        .iter()
        .filter(|job| {
            job.steps
                .iter()
                .any(|step| matches!(step.kind, StepKind::Handoff(HandoffStep::Open { .. })))
        })
        .map(|job| job.id.clone())
        .collect();
    if recipients.is_empty() {
        return;
    }
    let restores = sources_restores(jobs, &recipients);
    let assets = facts.config.release_assets.clone();
    let private_repo = !assets.is_empty() || restores.iter().any(|step| step.private_repo);
    let mut steps = head(facts, CHECKOUT_DEPTH, None);
    steps.push(step(StepKind::PrivateCheck));
    steps.extend(private_repo.then(|| step(StepKind::RepositoryPrivacy)));
    steps.extend(restores);
    let producer = Job {
        needs: vec![PLAN_JOB],
        runs_on: RunnerLabel::from_static(RUNNER_X64),
        permissions: Permissions(BTreeMap::from([
            (PermissionScope::Contents, Access::Read),
            (PermissionScope::PullRequests, Access::Read),
            (PermissionScope::Actions, Access::Read),
        ])),
        producer: Some(PrivateProducer {
            sources: sources.clone(),
            recipients,
            assets,
        }),
        steps,
        ..job(facts, PRIVATE_SOURCES_JOB)
    };
    let at = jobs
        .iter()
        .position(|job| job.id == PLAN_JOB)
        .map_or(0, |plan| plan + 1);
    jobs.insert(at, producer);
}

fn sources_restores(jobs: &[Job], recipients: &[JobId]) -> Vec<Step> {
    let Some(donor) = jobs
        .iter()
        .filter(|job| recipients.contains(&job.id))
        .find(|job| {
            job.steps
                .iter()
                .any(|step| matches!(step.kind, StepKind::CacheRestore(CacheKey::Sources { .. })))
        })
    else {
        return Vec::new();
    };
    donor
        .steps
        .iter()
        .filter(|step| {
            matches!(
                step.kind,
                StepKind::SourcesLocks(_) | StepKind::CacheRestore(CacheKey::Sources { .. })
            )
        })
        .map(|restore| Step {
            gate: None,
            any_gate: Vec::new(),
            skip_after_merge_group: None,
            reuse: None,
            skip_when_cold: false,
            when: When::Success,
            reads: None,
            hosted_only: false,
            setup_order: SetupOrder::Unordered,
            timeout_minutes: None,
            ..restore.clone()
        })
        .collect()
}
