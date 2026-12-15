// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{Gate, JobId, MERGE_GROUP_JOB, PlanFrom, PrRun, When};

use crate::gate::{
    ACTIVE_EVENT, NOT_CANCELLED, SAME_REPOSITORY, Setup, condition, merge_group_skipped,
};

const IS_CLOSED: &str = "github.event.action == 'closed'";

pub(crate) fn admission(
    when: When,
    gate: Option<&Gate>,
    pr: PrRun,
    needs: &[JobId],
    skip: Option<&PlanFrom>,
    after_lookup: bool,
) -> String {
    if when == When::ClosedPullRequest {
        let closed = format!("{IS_CLOSED} && {SAME_REPOSITORY}");
        return condition(when, gate, Setup::Before, pr, &[closed], &[]).unwrap_or_default();
    }
    let mut waits: Vec<String> = match gate.map(|gate| &gate.from) {
        Some(PlanFrom::Job(job)) => vec![format!("needs.{job}.result == 'success'")],
        Some(PlanFrom::WorkJob(_)) => vec![NOT_CANCELLED.to_owned()],
        _ => Vec::new(),
    };
    waits.extend(succeeded(when, needs));
    let skipped = skip.map(|from| merge_group_skipped(from, Setup::Before));
    let build = |waits: &[String]| {
        let waits: Vec<String> = waits.iter().cloned().chain(skipped.clone()).collect();
        condition(when, gate, Setup::Before, pr, &waits, &[])
    };
    let mut predicate = build(&waits);
    if after_lookup && !predicate.as_deref().is_some_and(has_status_function) {
        for part in lookup_tolerant(needs) {
            if !waits.contains(&part) {
                waits.push(part);
            }
        }
        predicate = build(&waits);
    }
    match predicate {
        Some(predicate) => format!(
            "${{{{ {ACTIVE_EVENT} && ({}) }}}}",
            predicate.trim_start_matches("${{ ").trim_end_matches(" }}")
        ),
        None => format!("${{{{ {ACTIVE_EVENT} }}}}"),
    }
}

pub(crate) fn has_status_function(condition: &str) -> bool {
    ["always()", "cancelled()", "failure()", "success()"]
        .iter()
        .any(|function| condition.contains(function))
}

pub(crate) fn succeeded(when: When, needs: &[JobId]) -> Vec<String> {
    match when {
        When::ScheduledOrDefaultBranchPushAfterNeeds | When::DefaultBranchPushAfterNeeds => needs
            .iter()
            .map(|need| format!("needs.{need}.result == 'success'"))
            .collect(),
        When::FinalizerAfterProducer | When::ForkPullRequestAfterProducer => vec![format!(
            "({})",
            needs
                .iter()
                .map(|need| format!("needs.{need}.result != 'skipped'"))
                .collect::<Vec<_>>()
                .join(" || ")
        )],
        _ => Vec::new(),
    }
}

pub(crate) fn lookup_tolerant(needs: &[JobId]) -> Vec<String> {
    std::iter::once(NOT_CANCELLED.to_owned())
        .chain(
            needs
                .iter()
                .filter(|need| need.as_str() != MERGE_GROUP_JOB)
                .map(|need| format!("needs.{need}.result == 'success'")),
        )
        .collect()
}
