// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use velnor_model::helper_gates::{
    BUDGET_MODES_HELPER, BUDGET_REQUIRED_CHECK_HELPER, BUDGET_STEP_HELPER, MBX_REMOTE_ACTION_HELPER,
};

use velnor_model::{
    Access, BUDGET_JOB_NAME, Concurrency, FullRun, GateNeed, Job, JobId, PermissionScope,
    Permissions, PlanFrom, PrCi, PullRequestCancel, PullRequestType, PushAfterMergeGroup,
    RepoFacts, RootSlug, SelectionName, Step, StepKind, Triggers, WORKFLOW_NAME, When,
    WorkflowPlan,
};

use crate::lane::PLAN_JOB;
use crate::plan::{BUDGET_JOB, CHECKOUT_DEPTH, RUST_JOB, job, step};
use crate::schedule::schedule;
use crate::units::Unit;

const BUDGET_RUNS: usize = 10;
const BUDGET_TIMEOUT_MINUTES: u16 = 10;

fn names_selection(facts: &RepoFacts) -> bool {
    facts.config.budget.is_some_and(|budget| budget.enabled())
        && facts
            .helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(BUDGET_MODES_HELPER))
}

fn names_selection_in_step(facts: &RepoFacts) -> bool {
    names_selection(facts)
        && facts
            .helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(BUDGET_STEP_HELPER))
}

fn names_required_check(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(BUDGET_REQUIRED_CHECK_HELPER))
}

/// The job whose steps run `velnor-ci plan`.
pub(crate) fn plan_job_id(single: bool) -> JobId {
    if single { RUST_JOB } else { PLAN_JOB }
}

pub(crate) fn expose_selection(facts: &RepoFacts, jobs: &mut [Job], single: bool, units: &[Unit]) {
    if !names_selection(facts) {
        return;
    }
    let plan = plan_job_id(single);
    if let Some(job) = jobs.iter_mut().find(|job| job.id == plan) {
        job.plan_outputs.extend(
            units
                .iter()
                .map(|unit| (unit.gate.clone(), GateNeed::Selected)),
        );
        job.plan_outputs.sort();
        job.plan_outputs.dedup();
    }
}

fn selection_name(facts: &RepoFacts, jobs: &[Job], plan: &JobId) -> Option<SelectionName> {
    if !names_selection(facts) {
        return None;
    }
    let roots: Vec<RootSlug> = jobs
        .iter()
        .find(|job| &job.id == plan)?
        .plan_outputs
        .iter()
        .filter(|(_, need)| *need == GateNeed::Selected)
        .map(|(slug, _)| slug.clone())
        .collect();
    (!roots.is_empty()).then(|| SelectionName {
        plan: plan.clone(),
        roots,
    })
}

pub(crate) fn budget_job(
    facts: &RepoFacts,
    jobs: &[Job],
    single: bool,
    after: &JobId,
) -> Option<Job> {
    if !facts.config.budget.is_some_and(|budget| budget.enabled()) {
        return None;
    }
    let selection = selection_name(facts, jobs, &plan_job_id(single));
    let in_step = names_selection_in_step(facts);
    let mut steps = vec![step(StepKind::Checkout {
        depth: CHECKOUT_DEPTH,
        sparse: None,
    })];
    steps.extend(
        facts
            .helper
            .iter()
            .map(|release| step(StepKind::InstallHelper(release.clone()))),
    );
    steps.push(step(StepKind::Budget {
        last: BUDGET_RUNS,
        selection: selection.clone().filter(|_| in_step),
        required_check: names_required_check(facts).then(|| facts.config.required_check.clone()),
    }));
    // A push the merge queue already tested skips its work and finishes in
    // seconds, so it is no sample of what its selection costs: the job does not
    // run for it.
    let skipped_after_queue =
        facts.config.push_after_merge_group == PushAfterMergeGroup::SkipWhenQueueRunPassed;
    let plan = plan_job_id(single);
    let mut needs = vec![after.clone()];
    if skipped_after_queue || selection.is_some() {
        needs.push(plan.clone());
    }
    Some(Job {
        name: Some(BUDGET_JOB_NAME.to_owned()),
        needs,
        skip_after_merge_group: skipped_after_queue.then_some(PlanFrom::Job(plan)),
        selection_name: selection.filter(|_| !in_step),
        when: if facts.config.full_run == FullRun::Off {
            When::DefaultBranchPushAfterNeeds
        } else {
            When::ScheduledOrDefaultBranchPushAfterNeeds
        },
        permissions: Permissions(BTreeMap::from([
            (PermissionScope::Actions, Access::Read),
            (PermissionScope::Contents, Access::Read),
        ])),
        timeout_minutes: BUDGET_TIMEOUT_MINUTES,
        steps,
        ..job(facts, BUDGET_JOB)
    })
}

pub(crate) fn triggers(facts: &RepoFacts, jobs: &[Job]) -> Triggers {
    Triggers {
        pull_request: PullRequestType::ALL
            .into_iter()
            .chain(
                (facts.config.skip_draft_pull_requests || facts.config.pr_ci == PrCi::Label)
                    .then_some(PullRequestType::ConvertedToDraft),
            )
            .chain((facts.config.pr_ci == PrCi::Label).then_some(PullRequestType::Labeled))
            .chain(
                jobs.iter()
                    .any(|job| job.when == When::ClosedPullRequest)
                    .then_some(PullRequestType::Closed),
            )
            .collect(),
        push_branch: Some(facts.config.default_branch.clone()),
        merge_group: true,
        schedule: schedule(facts),
        workflow_dispatch: true,
    }
}

pub(crate) fn workflow(facts: &RepoFacts, jobs: Vec<Job>) -> WorkflowPlan {
    let v30 = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(MBX_REMOTE_ACTION_HELPER));
    WorkflowPlan {
        name: WORKFLOW_NAME.to_owned(),
        triggers: triggers(facts, &jobs),
        concurrency: Concurrency {
            pull_requests: match facts.config.pr_ci {
                PrCi::Always => PullRequestCancel::OlderRuns,
                PrCi::Label => PullRequestCancel::OlderRunsExceptUnrelatedLabels,
            },
            push: facts.config.cancel_superseded_push,
        },
        permissions: Permissions(BTreeMap::from([(PermissionScope::Contents, Access::Read)])),
        fork_runner: facts.config.fork_runner.clone(),
        hosted_runners: facts.config.hosted_runners.clone(),
        trusted_runners: facts.config.trusted_runners.clone(),
        routing: velnor_model::Routing::default(),
        mbx_linker: v30.then(|| mbx_linker(facts)).flatten(),
        mbx_prefetch: v30
            && facts.config.mbx_prefetch
            && facts.config.mbx.routed()
            && facts.config.mbx_remote != velnor_model::MbxRemote::Off,
        mbx_scheduler: v30 && facts.config.mbx_scheduler,
        bun_env: if v30 {
            facts
                .config
                .bun
                .ci_env()
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect()
        } else {
            Vec::new()
        },
        bun_test_parallel: facts.config.bun.test_parallel,
        jobs,
    }
}

/// `rust-lld` maps every native link on a self-hosted Linux pool unless the
/// config names a validated selector; nothing is selected for a GitHub-hosted
/// pool.
fn mbx_linker(facts: &RepoFacts) -> Option<String> {
    let config = &facts.config;
    let self_hosted = !config.hosted_runners.contains(&config.runner)
        && !velnor_model::names_known_github_runner(config.runner.as_str());
    (config.mbx.routed() && self_hosted).then(|| {
        config.linker.as_ref().map_or_else(
            || velnor_model::RustCiConfig::DEFAULT_LINKER_SELECTOR.to_owned(),
            |linker| linker.as_str().to_owned(),
        )
    })
}

pub(crate) fn draft_guard(facts: &RepoFacts) -> Vec<Step> {
    let guarded = match facts.config.pr_ci {
        PrCi::Label => true,
        PrCi::Always => facts.config.skip_draft_pull_requests,
    };
    if guarded {
        vec![
            step(StepKind::SayDraftFailed),
            step(StepKind::FailOnDraftRun),
        ]
    } else {
        Vec::new()
    }
}
