// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{Gate, JobId, MERGE_GROUP_JOB, PlanFrom, PrRun, When};

use crate::gate::{ACTIVE_EVENT, NOT_CANCELLED, Setup, condition, merge_group_skipped};

/// The job-level condition of a job: the events it runs on, the plan it waits for, the jobs it
/// needs and the merge-group skip. `after_lookup` is set for a job that waits, directly or
/// through the jobs it needs, for the merge-group lookup job.
pub(crate) fn admission(
    when: When,
    gate: Option<&Gate>,
    pr: PrRun,
    needs: &[JobId],
    skip: Option<&PlanFrom>,
    after_lookup: bool,
) -> String {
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

/// A condition with a status function runs whatever the jobs before it did; one without runs
/// only when all of them succeeded.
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
        When::FinalizerAfterProducer => vec![format!(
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

/// The merge-group lookup job runs on a push to the default branch only, so it is skipped on
/// every other event. A job without a status function in its condition runs only when every
/// job before it in the chain of `needs` succeeded, so a skipped lookup would skip the jobs
/// that need it and every job after them. A status function lets them run; the success of the
/// jobs they need directly keeps the check the implicit one made. A job that has a status
/// function of its own needs none of this: a gate that runs `always()` already runs after a
/// skipped job, and a success check of its needs would stop it after a failed job.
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
