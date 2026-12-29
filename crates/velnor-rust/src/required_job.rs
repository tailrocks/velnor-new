// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use velnor_model::helper_gates::{
    CARRY_VERDICT_HELPER, EDIT_CARRY_HELPER, PRODUCER_NEEDED_BY_HELPER, VERDICT_RECORD_HELPER,
};

use velnor_model::{
    Access, GateNeed, Job, JobCondition, JobId, PermissionScope, Permissions, PrCi, PrRun,
    RepoFacts, RootSlug, RustRoot, RustSelection, Step, StepKind, VerdictJob, VerdictSpec, When,
};

use crate::harness::uses_nextest;
use crate::lane::PLAN_JOB;
use crate::plan::{RUST_JOB, gate_job, step};
use crate::required_size::needs_max_bytes;

pub(crate) const VERDICT_JOB: JobId = JobId::from_static("required");
fn tests_lane(job: &Job) -> Vec<RootSlug> {
    job.steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::Cargo(command) if command.reports_tests() => {
                step.reads.as_ref().map(|plan| plan.slug.clone())
            }
            _ => None,
        })
        .collect()
}

fn reusable_tests(job: &Job) -> BTreeMap<RootSlug, Vec<String>> {
    let mut lanes: BTreeMap<RootSlug, Vec<Option<&str>>> = BTreeMap::new();
    for step in &job.steps {
        if let (StepKind::Cargo(command), Some(plan)) = (&step.kind, &step.reads)
            && command.reports_tests()
        {
            lanes
                .entry(plan.slug.clone())
                .or_default()
                .push(step.reuse.as_ref().map(|reuse| reuse.id.as_str()));
        }
    }
    lanes
        .into_iter()
        .filter_map(|(slug, ids)| {
            let ids: Option<Vec<String>> =
                ids.into_iter().map(|id| id.map(str::to_owned)).collect();
            Some((slug, ids?))
        })
        .collect()
}

fn conditions(job: &Job) -> Vec<JobCondition> {
    let gate: Vec<JobCondition> = job
        .gate
        .iter()
        .flat_map(|gate| match gate.need {
            GateNeed::Selected => vec![JobCondition::Lane(gate.slug.clone())],
            GateNeed::Group => std::iter::once(JobCondition::Lane(gate.slug.clone()))
                .chain(
                    gate.group
                        .iter()
                        .map(|name| JobCondition::Group(gate.slug.clone(), name.clone())),
                )
                .collect(),
            GateNeed::PullRequestPackages => vec![JobCondition::PullRequestPackages(
                gate.slug.clone(),
                gate.packages.clone(),
            )],
            GateNeed::Policy => vec![JobCondition::Policy],
            GateNeed::Lint => vec![JobCondition::Lint(gate.slug.clone())],
            GateNeed::Doctests
            | GateNeed::DoctestsKnown
            | GateNeed::Docs
            | GateNeed::TestFilter
            | GateNeed::PackageArgs
            | GateNeed::Deny
            | GateNeed::Machete
            | GateNeed::TestsExpected => Vec::new(),
        })
        .collect();
    let skip = job
        .skip_after_merge_group
        .as_ref()
        .map(|_| JobCondition::MergeGroupNotPassed);
    let when = match job.when {
        When::FullAudit => Some(JobCondition::ScheduleOrDispatch),
        When::FullAuditOrPush => Some(JobCondition::ScheduleOrPushOrDispatch),
        When::Scheduled => Some(JobCondition::Schedule),
        When::ScheduledOrPush | When::ScheduledOrDefaultBranchPushAfterNeeds => {
            Some(JobCondition::ScheduleOrPush)
        }
        When::DefaultBranchPush | When::DefaultBranchPushAfterNeeds => {
            Some(JobCondition::DefaultBranchPush)
        }
        When::Success
        | When::NotCancelled
        | When::NotCancelledPostMerge
        | When::NotCancelledVerifiedTools
        | When::NotCancelledPostMergeVerifiedTools
        | When::Finalizer
        | When::Folded
        | When::FoldedVerifiedTools
        | When::FinalizerAfterProducer
        | When::ForkPullRequestAfterProducer
        | When::SaveBase
        | When::SaveBaseDecided
        | When::SaveSources
        | When::PullRequest
        | When::SaveDelta
        | When::SaveDeltaDecided
        | When::FetchSources
        | When::FetchSourcesVerifiedTools
        | When::BaseExpired
        | When::SavingRun
        | When::Always
        | When::PublishesCheck
        | When::PublishesCheckBeforeMerge
        | When::PreparesCacheVerdict
        | When::Failure
        | When::CacheDebug
        | When::ClearRunLabel
        | When::ClosedPullRequest
        | When::RestoreToolsUnlessLocal
        | When::SaveToolsUnlessLocal
        | When::LookupToolsOnNodeHit
        | When::PrimeToolsFromNetwork
        | When::SaveToolsOnDefaultBranch
        | When::FullAuditOrPullRequest
        | When::FullAuditOrPushOrPullRequest
        | When::SaveVerifiedTools(_) => None,
    };
    gate.into_iter().chain(when).chain(skip).collect()
}

fn needed_by(job: &Job) -> Option<JobCondition> {
    job.producer
        .as_ref()
        .map(|producer| JobCondition::NeededBy(producer.recipients.clone()))
}

pub(crate) fn spec(facts: &RepoFacts, plan: JobId, jobs: &[Job]) -> VerdictSpec {
    let by_consumers = facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(PRODUCER_NEEDED_BY_HELPER));
    VerdictSpec {
        plan,
        jobs: jobs
            .iter()
            .map(|job| {
                let mut when = conditions(job);
                when.extend(needed_by(job).filter(|_| by_consumers));
                VerdictJob {
                    reusable: job.reuse.is_some(),
                    reusable_tests: reusable_tests(job),
                    ..VerdictJob::new(job.id.clone(), when, tests_lane(job))
                }
            })
            .collect(),
    }
}

pub(crate) fn gate_outputs(jobs: &[Job]) -> Vec<(RootSlug, GateNeed)> {
    let slugs: BTreeSet<RootSlug> = jobs.iter().flat_map(tests_lane).collect();
    slugs
        .into_iter()
        .map(|slug| (slug, GateNeed::TestsExpected))
        .collect()
}

pub(crate) fn expose_in_single(jobs: &mut [Job]) {
    let outputs = gate_outputs(jobs);
    for job in jobs.iter_mut().filter(|job| job.id == RUST_JOB) {
        job.plan_outputs.clone_from(&outputs);
    }
}

pub(crate) fn carries(facts: &RepoFacts) -> bool {
    let gate = match facts.config.pr_ci {
        PrCi::Label => CARRY_VERDICT_HELPER,
        PrCi::Always => EDIT_CARRY_HELPER,
    };
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(gate))
}

pub(crate) fn verdict_job(
    facts: &RepoFacts,
    jobs: &[Job],
    single: bool,
    draft_guard: Vec<Step>,
    publishes_check: bool,
) -> Job {
    let on_label = facts.config.pr_ci == PrCi::Label;
    let carries = carries(facts);
    let strict = match (on_label, carries) {
        (true, _) => PrRun::Requested,
        (false, true) => PrRun::NotCarried,
        (false, false) => PrRun::Always,
    };
    let install_run = match (on_label, carries, publishes_check) {
        (true, true, true) => PrRun::CacheVerdictSetup,
        (true, true, false) => PrRun::RequestedOrIgnored,
        (true, false, true) | (false, _, _) => PrRun::Always,
        (true, false, false) => strict,
    };
    let install = facts.helper.as_ref().map(|release| Step {
        pr: install_run,
        when: if publishes_check && !draft_guard.is_empty() {
            When::PreparesCacheVerdict
        } else {
            When::Success
        },
        ..step(StepKind::InstallHelper(release.clone()))
    });
    let plan = if single { RUST_JOB } else { PLAN_JOB };
    let mut scopes = BTreeMap::from([(PermissionScope::Contents, Access::Read)]);
    if carries {
        scopes.insert(PermissionScope::Actions, Access::Read);
    }
    let permissions = Permissions(scopes);
    let (before_guard, after_guard) = if publishes_check {
        (install, None)
    } else {
        (None, install)
    };
    let carry_on = if on_label {
        PrRun::Ignored
    } else {
        PrRun::Carried
    };
    let records = carries
        && facts
            .helper
            .as_ref()
            .is_some_and(|release| release.version().at_least(VERDICT_RECORD_HELPER));
    let steps = records
        .then(|| step(StepKind::RecordPullRequest { carried: carry_on }))
        .into_iter()
        .chain(before_guard)
        .chain(draft_guard)
        .chain(after_guard)
        .chain([Step {
            pr: strict,
            ..step(StepKind::Verdict {
                spec: spec(facts, plan, jobs),
                needs_max_bytes: needs_max_bytes(facts, jobs),
            })
        }])
        .chain(on_label.then(|| Step {
            pr: PrRun::Unrequested,
            ..step(StepKind::FailWhenANeedFailed)
        }))
        .chain(carries.then(|| Step {
            pr: carry_on,
            ..step(StepKind::CarryRequiredVerdict(
                facts.config.required_check.clone(),
            ))
        }))
        .collect();
    Job {
        name: Some(facts.config.required_check.clone()),
        pr: if on_label && !carries {
            PrRun::Related
        } else {
            PrRun::Always
        },
        permissions,
        needs: jobs.iter().map(|job| job.id.clone()).collect(),
        when: When::Always,
        steps,
        ..gate_job(facts, VERDICT_JOB)
    }
}

#[must_use]
pub fn tests_expected(facts: &RepoFacts, root: &RustRoot, selection: &RustSelection) -> bool {
    root.members.iter().any(|member| match selection {
        RustSelection::None => false,
        RustSelection::All(_) => uses_nextest(&facts.config, member),
        RustSelection::Some(packages) => {
            packages.contains_key(&member.name) && uses_nextest(&facts.config, member)
        }
    })
}
