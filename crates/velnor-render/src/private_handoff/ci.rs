// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{HashMap, HashSet};

use velnor_model::{
    CacheKey, HandoffStep, Job, PlanFrom, PrivateProducer, Step, StepKind, When, WorkflowPlan,
};

use super::hold::{Hold, Reruns, queue_wait_minutes, timeout_minutes};
use super::producer::{Candidate, Guards, Name, any_selected, steps as producer_steps};
use super::recipients::escape;
use crate::event_gate::event_gate;
use crate::gate::{
    ACTIVE_EVENT, Setup, condition, event_test, gate_parts, merge_group_skipped, pr_parts,
};
use crate::gate_needs::lookup_tolerant;
use crate::rules::{RenderedJob, RenderedStep, Rule, RuleViolation};

#[cfg(test)]
mod tests;

pub(crate) struct QueueBudgets {
    memo: HashMap<String, u16>,
    visiting: HashSet<String>,
}

impl QueueBudgets {
    pub(crate) fn for_jobs(jobs: &[Job]) -> Result<Self, RuleViolation> {
        let mut budgets = Self {
            memo: HashMap::new(),
            visiting: HashSet::new(),
        };
        for job in jobs {
            budgets.budget(job, jobs)?;
        }
        Ok(budgets)
    }

    fn budget(&mut self, job: &Job, jobs: &[Job]) -> Result<u16, RuleViolation> {
        let id = job.id.to_string();
        if let Some(budget) = self.memo.get(&id) {
            return Ok(*budget);
        }
        if !self.visiting.insert(id.clone()) {
            return Err(RuleViolation {
                job: id.clone(),
                step: 0,
                rule: Rule::NeedsCycle(id),
            });
        }
        let waited = job
            .needs
            .iter()
            .filter_map(|id| jobs.iter().find(|other| &other.id == id))
            .try_fold(0, |waited, other| {
                self.budget(other, jobs).map(|budget| waited.max(budget))
            })?;
        let budget = job.timeout_minutes.saturating_add(waited);
        let previous = self.memo.insert(id.clone(), budget);
        self.visiting.remove(&id);
        Ok(match previous {
            Some(previous) => previous,
            None => budget,
        })
    }

    fn get(&self, job: &Job) -> u16 {
        match self.memo.get(job.id.as_str()) {
            Some(budget) => *budget,
            None => job.timeout_minutes,
        }
    }
}

pub(crate) fn candidates(
    producer: &PrivateProducer,
    plan: &WorkflowPlan,
    budgets: &QueueBudgets,
) -> Vec<Candidate> {
    producer
        .recipients
        .iter()
        .filter_map(|id| plan.jobs.iter().find(|job| &job.id == id))
        .map(|job| candidate(job, producer, budgets))
        .collect()
}

pub(crate) fn job_condition(candidates: &[Candidate], job: &Job, plan: &WorkflowPlan) -> String {
    let mut parts = vec![ACTIVE_EVENT.to_owned(), super::trusted_run()];
    parts.extend(any_selected(candidates));
    if plan.follows_merge_group_lookup(job) {
        parts.extend(lookup_tolerant(&job.needs));
    }
    format!("${{{{ {} }}}}", parts.join(" && "))
}

fn hold(
    job: &Job,
    plan: &WorkflowPlan,
    candidates: &[Candidate],
    configured: Option<bool>,
    explicit_runner: bool,
) -> Option<Hold> {
    Hold::of(
        candidates,
        job.runs_on.as_str(),
        crate::job_helper::release_of(job, plan),
        Reruns::FailedJobs,
        configured,
        explicit_runner,
    )
}

fn queue_wait(
    job: &Job,
    plan: &WorkflowPlan,
    configured: Option<bool>,
    explicit_runner: bool,
) -> u16 {
    queue_wait_minutes(
        job.runs_on.as_str(),
        crate::job_helper::release_of(job, plan),
        configured,
        explicit_runner,
    )
}

pub(crate) fn with_producer(
    job: &Job,
    plan: &WorkflowPlan,
    budgets: &QueueBudgets,
    mut steps: Vec<RenderedStep>,
) -> Vec<RenderedStep> {
    let Some(producer) = &job.producer else {
        return steps;
    };
    let restore = job.steps.iter().find_map(|step| match &step.kind {
        StepKind::CacheRestore(CacheKey::Sources { lane, .. }) => {
            Some(crate::gate::sources_step(lane.slug()))
        }
        _ => None,
    });
    let candidates = candidates(producer, plan, budgets);
    steps.extend(producer_steps(
        &producer.sources,
        &producer.assets,
        &candidates,
        restore.as_deref(),
        Guards {
            checked: true,
            saves: crate::job_helper::release_of(job, plan).is_some_and(|helper| {
                helper
                    .version()
                    .at_least(velnor_model::helper_gates::PRIVATE_CACHE_RECHECK_HELPER)
            }),
            hold: hold(
                job,
                plan,
                &candidates,
                producer.sources.hold,
                producer.sources.runner.is_some(),
            ),
            queue_wait_minutes: queue_wait(
                job,
                plan,
                producer.sources.hold,
                producer.sources.runner.is_some(),
            ),
        },
    ));
    steps
}

pub(crate) fn shaped(
    mut rendered: RenderedJob,
    job: &Job,
    plan: &WorkflowPlan,
    budgets: &QueueBudgets,
) -> RenderedJob {
    let Some(producer) = &job.producer else {
        return rendered;
    };
    let candidates = candidates(producer, plan, budgets);
    rendered.condition = Some(job_condition(&candidates, job, plan));
    rendered
        .environment
        .clone_from(&producer.sources.environment);
    rendered.no_deployment = true;
    rendered.fork_runner = None;
    rendered.trusted_runner = None;
    let hold = hold(
        job,
        plan,
        &candidates,
        producer.sources.hold,
        producer.sources.runner.is_some(),
    );
    rendered.timeout_minutes = timeout_minutes(
        &candidates,
        queue_wait(
            job,
            plan,
            producer.sources.hold,
            producer.sources.runner.is_some(),
        ),
        hold,
    );
    if !producer.assets.is_empty() {
        rendered.cache_mode = Some("write".to_owned());
    }
    rendered
}

fn candidate(job: &Job, producer: &PrivateProducer, budgets: &QueueBudgets) -> Candidate {
    let fetch = job.steps.iter().find_map(|step| match &step.kind {
        StepKind::PrivateFetch {
            manifests,
            filled,
            listed,
            ..
        } => Some(vec![crate::private_steps::token_fetch(
            manifests, filled, *listed,
        )]),
        _ => None,
    });
    let cached = job
        .steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::CacheRestore(CacheKey::Sources { .. })));
    let assets = job.steps.iter().any(
        |step| matches!(&step.kind, StepKind::Handoff(HandoffStep::Open { assets, .. }) if !assets.is_empty()),
    );
    Candidate {
        key: job.id.to_string(),
        name: name(job),
        timeout_minutes: budgets.get(job),
        selected: selected(job),
        fetches: fetch.unwrap_or_default(),
        cached,
        assets: assets && !producer.assets.is_empty(),
        optional: false,
    }
}

fn name(job: &Job) -> Name {
    let plain = job.name.clone().unwrap_or_else(|| job.id.to_string());
    if let Some(event) = event_test(job.pr).filter(|_| job.name.is_some()) {
        let quoted = escape(&plain).replace('\'', "''");
        return Name::Expression(format!(
            "{event} && '{quoted}' || '{quoted} (ignored event)'"
        ));
    }
    Name::Plain(plain)
}

fn bare(expression: &str) -> String {
    expression
        .trim_start_matches("${{ ")
        .trim_end_matches(" }}")
        .to_owned()
}

fn selected(job: &Job) -> Vec<String> {
    let mut parts = Vec::new();
    if matches!(
        job.when,
        When::Scheduled
            | When::ScheduledOrPush
            | When::DefaultBranchPush
            | When::DefaultBranchPushAfterNeeds
            | When::ScheduledOrDefaultBranchPushAfterNeeds
    ) {
        parts.push(event_gate(job.when));
    }
    parts.extend(
        job.skip_after_merge_group
            .as_ref()
            .map(|from| merge_group_skipped(from, Setup::Before)),
    );
    parts.extend(pr_parts(job.pr));
    if let Some(gate) = job
        .gate
        .as_ref()
        .filter(|gate| gate.from != PlanFrom::ThisJob)
    {
        parts.extend(gate_parts(gate, false));
    }
    if let Some(step) = job
        .steps
        .iter()
        .find(|step| step.kind == StepKind::Handoff(HandoffStep::Keygen))
    {
        parts.extend(step_parts(step));
    }
    let mut unique: Vec<String> = Vec::new();
    for part in parts {
        if !unique.contains(&part) {
            unique.push(part);
        }
    }
    unique
}

fn step_parts(step: &Step) -> Option<String> {
    let gate = step
        .gate
        .as_ref()
        .filter(|gate| gate.from != PlanFrom::ThisJob);
    condition(When::Success, gate, Setup::Before, step.pr, &[], &[])
        .map(|text| format!("({})", bare(&text)))
}
