// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    BUDGET_JOB_NAME, BUDGET_STEP_NAME, GateNeed, Job, PrRun, Selection, SelectionName, StepKind,
};

use crate::event_gate::event_gate;
use crate::gate::{ACTIVE_EVENT, Setup, event_test, merge_group_skipped, pr_parts};

/// The expression for the title of a job, when it needs one: the title of the
/// job that records the selection of its run, the title of the required check,
/// or the title of a job whose check the pull request events may ignore.
pub(crate) fn title(job: &Job) -> Option<String> {
    match &job.selection_name {
        Some(name) => Some(expression(name, job)),
        None => check_name(job.name.as_ref(), job.pr, gives_verdict(job)),
    }
}

fn gives_verdict(job: &Job) -> bool {
    job.steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::Verdict { .. }))
}

fn check_name(name: Option<&String>, pr: PrRun, required: bool) -> Option<String> {
    let name = name?;
    let parts: Vec<&str> = required
        .then_some(ACTIVE_EVENT)
        .into_iter()
        .chain(event_test(pr))
        .collect();
    if parts.is_empty() {
        return None;
    }
    let ran = parts.join(" && ");
    let quoted = name.replace('\'', "''");
    Some(format!(
        "${{{{ {ran} && '{quoted}' || '{quoted} (ignored event)' }}}}"
    ))
}

fn guard(job: &Job) -> String {
    let mut parts = vec![ACTIVE_EVENT.to_owned(), event_gate(job.when)];
    parts.extend(crate::gate_needs::succeeded(job.when, &job.needs));
    parts.extend(
        job.skip_after_merge_group
            .as_ref()
            .map(|from| merge_group_skipped(from, Setup::Before)),
    );
    parts.extend(pr_parts(job.pr));
    parts.join(" && ")
}

fn selected(name: &SelectionName) -> String {
    let modes: Vec<String> = name
        .roots
        .iter()
        .map(|slug| {
            format!(
                "needs.{}.outputs.{}",
                name.plan,
                GateNeed::Selected.output_name(slug)
            )
        })
        .collect();
    let any = |selection: Selection| {
        modes
            .iter()
            .map(|mode| format!("{mode} == '{}'", selection.plan_value()))
            .collect::<Vec<_>>()
            .join(" || ")
    };
    let every = modes
        .iter()
        .map(|mode| format!("{mode} == '{}'", Selection::Nothing.plan_value()))
        .collect::<Vec<_>>()
        .join(" && ");
    format!(
        "({}) && '{}' || (({}) && '{}' || (({every}) && '{}' || 'unknown'))",
        any(Selection::Full),
        Selection::Full.name(),
        any(Selection::Affected),
        Selection::Affected.name(),
        Selection::Nothing.name(),
    )
}

fn expression(name: &SelectionName, job: &Job) -> String {
    let ran = guard(job);
    let selected = selected(name);
    format!(
        "${{{{ ({ran}) && format('{BUDGET_JOB_NAME} ({{0}})', {selected}) || '{BUDGET_JOB_NAME}' }}}}"
    )
}

pub(crate) fn step_title(name: &SelectionName) -> String {
    let selected = selected(name);
    format!("${{{{ format('{BUDGET_STEP_NAME} ({{0}})', {selected}) }}}}")
}

pub(crate) fn selection_value(name: &SelectionName) -> String {
    format!("${{{{ {} }}}}", selected(name))
}
