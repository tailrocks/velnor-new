// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CargoCommand, Gate, GateNeed, HelperCommand, Job, PrRun, RepoFacts, Step, StepKind, When,
};

use crate::lane::{Lane, policy_job};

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

pub(crate) fn append(host: &mut Job, from: &Job, steps: impl Iterator<Item = Step>) {
    let pr = if from.pr == host.pr {
        PrRun::Always
    } else {
        from.pr
    };
    host.steps.extend(steps.map(|step| Step {
        when: When::Finalizer,
        pr,
        ..step
    }));
}

fn widenable(gate: Option<&Gate>) -> bool {
    gate.is_none_or(|gate| gate.need == GateNeed::Selected && gate.also.is_empty())
}

fn widen(gate: Option<Gate>) -> Option<Gate> {
    gate.map(|gate| Gate {
        need: GateNeed::SelectedOrPolicy,
        ..gate
    })
}

pub(crate) fn policy(facts: &RepoFacts, jobs: &mut [Job], deltas: bool) -> bool {
    let Some(host) = jobs.iter_mut().find(|job| job.id == crate::plan::RUST_JOB) else {
        return false;
    };
    let policy = policy_job(facts, &Lane::policy(true, true, deltas));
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
    for slot in slots {
        host.steps[slot].gate = widen(host.steps[slot].gate.take());
    }
    append(host, &policy, commands.into_iter().cloned());
    true
}
