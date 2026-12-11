// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{Gate, JobId, PlanFrom, PrRun, When};

use crate::gate::{SAME_REPOSITORY, Setup, admission as guarded, condition};

const IS_CLOSED: &str = "github.event.action == 'closed'";

pub(crate) fn admission(
    when: When,
    gate: Option<&Gate>,
    pr: PrRun,
    needs: &[JobId],
    skip: Option<&PlanFrom>,
) -> String {
    match when {
        When::ClosedPullRequest => {
            let closed = format!("{IS_CLOSED} && {SAME_REPOSITORY}");
            condition(when, gate, Setup::Before, pr, &[closed], &[]).unwrap_or_default()
        }
        _ => guarded(when, gate, pr, needs, skip),
    }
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
