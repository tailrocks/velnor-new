// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod image_wake;

use std::collections::BTreeMap;
use velnor_model::helper_gate::HelperGate;
use velnor_model::helper_gates::{
    CACHE_AFTER_PRODUCER_HELPER, CHECK_RUN_HELPER, NOT_GENERATED_HELPER, REPORT_FIELDS_HELPER,
    TOOLS_SAVED_KEY_HELPER,
};

use crate::lane::{PLAN_JOB, present_plan_job, used_outputs};
use crate::plan::{HELPER_JOB, job, step};
use crate::required_size::needs_max_bytes;
use velnor_model::{
    Access, CACHE_CHECK, CI_RUN_LABEL, CacheKey, CacheVerdict, Job, JobId, MisePlatform,
    PermissionScope, Permissions, PrCi, PrRun, PushAfterMergeGroup, RepoFacts, Step, StepKind,
    ToolsLocalVerb, ToolsTelemetry, When, names_known_github_runner,
};

fn publishes_check(facts: &RepoFacts) -> bool {
    !facts.config.cache_check_blocks
        && helper_at_least(facts, CHECK_RUN_HELPER)
        && isolated_writer(facts)
}

fn isolated_writer(facts: &RepoFacts) -> bool {
    let config = &facts.config;
    if config.gate_declared() {
        return true;
    }
    let runner = &config.gate_runner;
    names_known_github_runner(runner.as_str())
        && config.hosted_runners.contains(runner)
        && !config.hosted_runners.declares_self_hosted(runner.as_str())
        && config.trusted_runners.for_runner(runner).is_none()
        && MisePlatform::runner(runner.as_str()).is_some_and(|platform| {
            facts.helper.as_ref().is_some_and(|release| {
                let key = platform.lock_key();
                release.digests().keys().any(|pinned| {
                    pinned.file_suffix() == key && release.launcher_digests().contains_key(pinned)
                })
            })
        })
}

const NEXTEST_ARTIFACTS_FROM: (u64, u64, u64) = (0, 9, 123);

fn nextest_lock_has_artifacts(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    match (
        parts.next().flatten(),
        parts.next().flatten(),
        parts.next().flatten(),
    ) {
        (Some(major), Some(minor), Some(patch)) => (major, minor, patch) >= NEXTEST_ARTIFACTS_FROM,
        _ => false,
    }
}

fn helper_at_least(facts: &RepoFacts, gate: HelperGate) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(gate))
}

fn not_generated(facts: &RepoFacts) -> Option<&'static str> {
    let refused = facts.private_sources.is_some()
        && helper_at_least(facts, NOT_GENERATED_HELPER)
        && !crate::base_cache::writes_base(facts);
    refused.then_some("private dependencies")
}

fn instrument(facts: &RepoFacts, jobs: &mut [Job]) -> Vec<JobId> {
    let nextest_artifacts = crate::mise::nextest_tool(&facts.tools)
        .and_then(|name| facts.tools.tools.get(name))
        .is_some_and(|pin| {
            !pin.locked.is_empty()
                && pin
                    .locked
                    .iter()
                    .all(|lock| nextest_lock_has_artifacts(&lock.version))
        });
    let not_generated = not_generated(facts);
    let optional_saves = helper_at_least(facts, REPORT_FIELDS_HELPER);
    let saved_keys = facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(TOOLS_SAVED_KEY_HELPER));
    let mut producers = Vec::new();
    for job in jobs {
        let saves = job
            .steps
            .iter()
            .any(|step| matches!(step.kind, StepKind::CacheSave(_)));
        if !job.steps.iter().any(|step| step.kind.runs_cargo()) && !saves {
            continue;
        }
        attach_metrics(
            job,
            nextest_artifacts,
            saved_keys,
            not_generated,
            optional_saves,
        );
        producers.push(job.id.clone());
    }
    producers
}

fn cache_job(
    facts: &RepoFacts,
    jobs: &[Job],
    producers: &[JobId],
    maintenance: Option<&Job>,
    publishes: bool,
) -> Job {
    let producers: Vec<&Job> = jobs
        .iter()
        .filter(|job| producers.contains(&job.id))
        .chain(maintenance)
        .collect();
    let needs: Vec<JobId> = producers.iter().map(|job| job.id.clone()).collect();
    let after_producer =
        !facts.config.cache_check_blocks && helper_at_least(facts, CACHE_AFTER_PRODUCER_HELPER);
    let advisory_fallback =
        !publishes && !facts.config.cache_check_blocks && helper_at_least(facts, CHECK_RUN_HELPER);
    let when = if publishes {
        When::ForkPullRequestAfterProducer
    } else if after_producer && !advisory_fallback {
        When::FinalizerAfterProducer
    } else {
        When::Finalizer
    };
    let needs_max_bytes = needs_max_bytes(facts, producers);
    let mut steps: Vec<_> = facts
        .helper
        .iter()
        .map(|release| step(StepKind::InstallHelper(release.clone())))
        .collect();
    steps.extend([
        step(StepKind::DownloadMetrics(CacheVerdict::FailsStep)),
        step(StepKind::CheckMetrics {
            needs_max_bytes,
            trusted_api: true,
            verdict: CacheVerdict::FailsStep,
        }),
    ]);
    let mut cache = Job {
        name: Some(CACHE_CHECK.to_owned()),
        needs,
        when,
        pr: match (advisory_fallback, facts.config.pr_ci) {
            (true, PrCi::Label) => PrRun::Related,
            _ => crate::plan::quick(facts),
        },
        steps,
        ..job(facts, JobId::from_static("cache"))
    };
    cache
        .permissions
        .0
        .insert(PermissionScope::Actions, Access::Read);
    cache
}

fn publish_check(
    facts: &RepoFacts,
    jobs: &[Job],
    producers: &[JobId],
    maintenance: Option<&mut Job>,
    required: &mut Job,
) {
    let verdict = |own_status| CacheVerdict::PublishesCheck {
        producers: producers.to_vec(),
        own_status,
    };
    let steps = |verdict: CacheVerdict, when, pr, needs_max_bytes| {
        [
            StepKind::DownloadMetrics(verdict.clone()),
            StepKind::CheckMetrics {
                needs_max_bytes,
                trusted_api: true,
                verdict,
            },
        ]
        .map(|kind| Step {
            when,
            pr,
            ..step(kind)
        })
    };
    let before_merge = if maintenance.is_some() {
        When::PublishesCheckBeforeMerge
    } else {
        When::PublishesCheck
    };
    required.permissions.0.extend([
        (PermissionScope::Actions, Access::Read),
        (PermissionScope::Checks, Access::Write),
    ]);
    required.steps.extend(steps(
        verdict(false),
        before_merge,
        match facts.config.pr_ci {
            PrCi::Always => PrRun::Always,
            PrCi::Label => PrRun::Related,
        },
        needs_max_bytes(facts, jobs.iter()),
    ));
    if let Some(maintenance) = maintenance {
        maintenance.needs = producers.to_vec();
        maintenance
            .permissions
            .0
            .insert(PermissionScope::Checks, Access::Write);
        let lanes = jobs.iter().filter(|job| producers.contains(&job.id));
        maintenance.steps.extend(steps(
            verdict(true),
            When::Finalizer,
            PrRun::Always,
            needs_max_bytes(facts, lanes),
        ));
    }
}

fn attach_metrics(
    job: &mut Job,
    nextest_artifacts: bool,
    saved_keys: bool,
    not_generated: Option<&'static str>,
    optional_saves: bool,
) {
    let caches: Vec<CacheKey> = job
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::CacheRestore(key) => Some(key.clone()),
            _ => None,
        })
        .collect();
    let saved: Vec<_> = job
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::CacheSave(key) => Some(key.clone()),
            _ => None,
        })
        .collect();
    let saves_cache = saved.iter().any(|key| key.family() != "tools");
    let saved = if optional_saves {
        saved
    } else {
        caches.clone()
    };
    let not_generated = not_generated.filter(|_| !saves_cache).map(str::to_owned);
    let unsuppressed: Vec<CacheKey> = caches
        .iter()
        .filter(|key| job.id == HELPER_JOB && matches!(key, CacheKey::Target { .. }))
        .cloned()
        .collect();
    let has = |verb| {
        job.steps
            .iter()
            .any(|step| matches!(&step.kind, StepKind::ToolsLocal(found, _) if *found == verb))
    };
    let node_tools = ToolsTelemetry {
        restore: has(ToolsLocalVerb::RecordRestore),
        save: has(ToolsLocalVerb::RecordSave),
        saved_key: has(ToolsLocalVerb::RecordSavedKey),
    };
    job.steps.extend(
        [
            StepKind::ReportCaches {
                caches,
                saved,
                nextest_artifacts,
                node_tools,
                saved_keys,
                not_generated,
                unsuppressed,
            },
            StepKind::UploadMetrics,
        ]
        .into_iter()
        .map(|kind| Step {
            when: When::Finalizer,
            ..step(kind)
        }),
    );
}

fn label_reset(facts: &RepoFacts) -> Option<Job> {
    (facts.config.pr_ci == PrCi::Label).then(|| Job {
        name: Some(format!("Remove the {CI_RUN_LABEL} label")),
        needs: vec![crate::required_job::VERDICT_JOB],
        when: When::ClearRunLabel,
        pr: PrRun::Quick,
        permissions: Permissions(BTreeMap::from([(
            PermissionScope::PullRequests,
            Access::Write,
        )])),
        steps: vec![step(StepKind::ClearRunLabel)],
        ..job(facts, JobId::from_static("ci-run-label"))
    })
}

pub(crate) fn finish(facts: &RepoFacts, jobs: &mut Vec<Job>, single: bool, draft_guard: Vec<Step>) {
    if facts.config.push_after_merge_group == PushAfterMergeGroup::SkipWhenQueueRunPassed {
        crate::merge_group_skip::ask(facts, jobs, single);
    }
    crate::merge_queue_check::ask(facts, jobs, single);
    let mut trim = crate::base_cache_trim::trim_job(facts, jobs);
    let producers = instrument(facts, jobs);
    let publishes = publishes_check(facts);
    let cache = cache_job(facts, jobs, &producers, trim.as_ref(), publishes);
    if facts.config.cache_check_blocks {
        jobs.push(cache.clone());
    }
    let mut required =
        crate::required_job::verdict_job(facts, jobs, single, draft_guard, publishes);
    if publishes {
        publish_check(facts, jobs, &producers, trim.as_mut(), &mut required);
    }
    let budget = crate::plan_budget::budget_job(facts, jobs, single, &required.id);
    jobs.extend(trim);
    jobs.push(required);
    jobs.extend(budget);
    jobs.extend(label_reset(facts));
    jobs.extend(image_wake::job(facts));
    let closed = crate::base_cache_trim::closed_job(facts, jobs);
    jobs.extend(closed);
    if !facts.config.cache_check_blocks {
        jobs.push(cache);
    }
}

pub fn finish_present(facts: &RepoFacts, jobs: &mut Vec<Job>) {
    if facts.helper.is_none()
        || jobs
            .iter()
            .any(|job| job.id == crate::required_job::VERDICT_JOB)
    {
        return;
    }
    let trim = crate::base_cache_trim::standalone_job(facts);
    if jobs.is_empty() {
        jobs.extend(trim);
        return;
    }
    if !jobs.iter().any(|job| job.id == PLAN_JOB) {
        let outputs = used_outputs(jobs);
        jobs.insert(0, present_plan_job(facts, outputs));
    }
    crate::merge_queue_check::ask(facts, jobs, false);
    let verdict = crate::required_job::verdict_job(
        facts,
        jobs,
        false,
        crate::plan_budget::draft_guard(facts),
        false,
    );
    jobs.extend(trim);
    jobs.push(verdict);
    jobs.extend(label_reset(facts));
}

#[cfg(test)]
mod tests {
    use super::nextest_lock_has_artifacts;

    #[test]
    fn nextest_artifacts_start_at_0_9_123() {
        assert!(!nextest_lock_has_artifacts("0.9.122"));
        assert!(nextest_lock_has_artifacts("0.9.123"));
        assert!(nextest_lock_has_artifacts("0.9.152"));
        assert!(nextest_lock_has_artifacts("0.10.0"));
        assert!(nextest_lock_has_artifacts("1.0.0"));
        assert!(!nextest_lock_has_artifacts("0.8.999"));
    }

    #[test]
    fn a_version_that_is_not_a_triple_has_no_artifacts() {
        for version in ["", "0.9", "0.9.x", "0.9.123-rc1", "latest", "0..123"] {
            assert!(!nextest_lock_has_artifacts(version), "{version}");
        }
    }
}
