// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CacheKey, HandoffStep, Job, PlanFrom, PrRun, PrivateProducer, Step, StepKind, When,
    WorkflowPlan,
};

use super::producer::{Candidate, Name, any_selected, steps as producer_steps, timeout_minutes};
use super::recipients::escape;
use crate::event_gate::event_gate;
use crate::gate::{
    ACTIVE_EVENT, RELATED_EVENT, Setup, condition, gate_parts, merge_group_skipped, pr_parts,
};
use crate::rules::{RenderedJob, RenderedStep};

pub(crate) fn candidates(producer: &PrivateProducer, plan: &WorkflowPlan) -> Vec<Candidate> {
    producer
        .recipients
        .iter()
        .filter_map(|id| plan.jobs.iter().find(|job| &job.id == id))
        .map(|job| candidate(job, producer, plan))
        .collect()
}

pub(crate) fn job_condition(candidates: &[Candidate]) -> String {
    let mut parts = vec![ACTIVE_EVENT.to_owned(), super::trusted_run()];
    parts.extend(any_selected(candidates));
    format!("${{{{ {} }}}}", parts.join(" && "))
}

pub(crate) fn with_producer(
    job: &Job,
    plan: &WorkflowPlan,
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
    steps.extend(producer_steps(
        &producer.sources,
        &producer.assets,
        &candidates(producer, plan),
        restore.as_deref(),
        true,
    ));
    steps
}

pub(crate) fn shaped(mut rendered: RenderedJob, job: &Job, plan: &WorkflowPlan) -> RenderedJob {
    let Some(producer) = &job.producer else {
        return rendered;
    };
    let candidates = candidates(producer, plan);
    rendered.condition = Some(job_condition(&candidates));
    rendered
        .environment
        .clone_from(&producer.sources.environment);
    rendered.no_deployment = true;
    rendered.fork_runner = None;
    rendered.trusted_runner = None;
    rendered.timeout_minutes = timeout_minutes(&candidates);
    if !producer.assets.is_empty() {
        rendered.cache_mode = Some("write".to_owned());
    }
    rendered
}

fn candidate(job: &Job, producer: &PrivateProducer, plan: &WorkflowPlan) -> Candidate {
    let fetch = job.steps.iter().find_map(|step| match &step.kind {
        StepKind::PrivateFetch {
            manifests,
            filled,
            filled_private,
            listed,
            ..
        } => Some(crate::private_steps::token_fetches(
            manifests,
            filled,
            *filled_private,
            *listed,
        )),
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
        timeout_minutes: queue_budget(job, plan, 0),
        selected: selected(job),
        fetches: fetch.unwrap_or_default(),
        cached,
        assets: assets && !producer.assets.is_empty(),
    }
}

fn name(job: &Job) -> Name {
    let plain = job.name.clone().unwrap_or_else(|| job.id.to_string());
    if job.name.is_some() && job.pr == PrRun::Related {
        let quoted = escape(&plain).replace('\'', "''");
        return Name::Expression(format!(
            "{RELATED_EVENT} && '{quoted}' || '{quoted} (ignored event)'"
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

fn queue_budget(job: &Job, plan: &WorkflowPlan, depth: usize) -> u16 {
    let waited = job
        .needs
        .iter()
        .filter_map(|id| plan.jobs.iter().find(|other| &other.id == id))
        .filter(|_| depth < plan.jobs.len())
        .map(|other| queue_budget(other, plan, depth + 1))
        .max()
        .unwrap_or(0);
    job.timeout_minutes.saturating_add(waited)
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
