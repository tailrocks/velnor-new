// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Access, CargoCommand, Gate, GateNeed, HelperCommand, Job, LintJob, LintKind, LintPlacement,
    PlanFrom, PrRun, RepoFacts, Step, StepKind, When,
};

use crate::lane::{Lane, policy_job};

const FOLD_MAX_MINUTES: u16 = 10;
const ONE_JOB: bool = true;
const EARLY_PLAN: bool = true;

fn is_head(step: &Step) -> bool {
    matches!(
        step.kind,
        StepKind::Checkout { .. }
            | StepKind::InstallHelper(_)
            | StepKind::Helper(HelperCommand::Plan)
    )
}

fn is_policy_command(step: &Step) -> bool {
    matches!(
        step.kind,
        StepKind::Cargo(CargoCommand::Deny { .. } | CargoCommand::Machete)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fold {
    On,
    Off,
}

fn shares(host: &Job, job: &Job) -> bool {
    job.runs_on == host.runs_on
        && job.machine == host.machine
        && job.pr == host.pr
        && host.gate.is_none()
        && host.needs.is_empty()
        && host
            .permissions
            .0
            .values()
            .all(|access| *access <= Access::Read)
        && job.permissions.0.iter().all(|(scope, access)| {
            host.permissions
                .0
                .get(scope)
                .is_some_and(|granted| granted >= access)
        })
}

fn is_folded(step: &Step) -> bool {
    matches!(step.when, When::Folded | When::FoldedVerifiedTools)
}

pub(crate) fn beside_a_credential(jobs: &[Job]) -> bool {
    jobs.iter().any(|job| {
        job.steps.iter().any(is_folded) && job.steps.iter().any(|step| step.kind.holds_credential())
    })
}

fn append(host: &mut Job, steps: impl Iterator<Item = Step>) {
    let steps: Vec<Step> = steps
        .map(|step| Step {
            when: When::Folded,
            pr: PrRun::Always,
            ..step
        })
        .collect();
    host.timeout_minutes = steps
        .iter()
        .filter_map(|step| step.timeout_minutes)
        .fold(host.timeout_minutes, u16::saturating_add);
    host.steps.extend(steps);
}

fn widenable(gate: Option<&Gate>) -> bool {
    gate.is_none_or(|gate| gate.need == GateNeed::Selected && gate.also.is_empty())
}

fn widen(step: &mut Step, policy: &[Gate]) {
    if let Some(selected) = step.gate.take() {
        step.any_gate = std::iter::once(selected)
            .chain(policy.iter().cloned())
            .collect();
    }
}

pub(crate) fn host(jobs: &mut [Job], single: bool, fold: Fold) -> Option<&mut Job> {
    jobs.iter_mut()
        .find(|job| single && fold == Fold::On && job.id == crate::plan::RUST_JOB)
}

pub(crate) fn policy(facts: &RepoFacts, host: &mut Job, deltas: bool) -> bool {
    let policy = policy_job(facts, &Lane::policy(ONE_JOB, EARLY_PLAN, deltas));
    if !shares(host, &policy) {
        return false;
    }
    let (commands, setup): (Vec<&Step>, Vec<&Step>) = policy
        .steps
        .iter()
        .filter(|step| !is_head(step))
        .partition(|step| is_policy_command(step));
    let slots: Option<Vec<usize>> = setup
        .iter()
        .map(|step| {
            host.steps
                .iter()
                .position(|found| found.kind == step.kind && widenable(found.gate.as_ref()))
        })
        .collect();
    let Some(slots) = slots else {
        return false;
    };
    let gates: Vec<Gate> = commands
        .iter()
        .filter_map(|step| step.gate.clone())
        .collect();
    for slot in slots {
        widen(&mut host.steps[slot], &gates);
    }
    append(host, commands.into_iter().cloned());
    true
}

pub(crate) fn lint(facts: &RepoFacts, host: &mut Job, lint: &LintJob, job: &Job) -> bool {
    let foldable = lint.placement == LintPlacement::Lane
        && !matches!(
            lint.kind,
            LintKind::GeneratedCheck { .. } | LintKind::SecretPatterns { .. }
        )
        && lint.timeout_minutes <= FOLD_MAX_MINUTES
        && !lint.planned()
        && job.gate.is_none()
        && job.needs.is_empty()
        && shares(host, job);
    if !foldable {
        return false;
    }
    let skip = crate::merge_group_skip::enabled(facts).then_some(PlanFrom::ThisJob);
    append(
        host,
        job.steps
            .iter()
            .filter(|step| !is_head(step))
            .map(|step| Step {
                timeout_minutes: Some(lint.timeout_minutes),
                skip_after_merge_group: skip.clone(),
                ..step.clone()
            }),
    );
    true
}

#[cfg(test)]
#[path = "fold_tests.rs"]
mod tests;
