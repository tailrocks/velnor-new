// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{JobId, MERGE_GROUP_JOB, When};

use crate::gate::NOT_CANCELLED;

pub(crate) fn succeeded(when: When, needs: &[JobId]) -> Vec<String> {
    let mut parts = match when {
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
    };
    parts.extend(lookup_tolerant(needs));
    parts
}

/// The merge-group lookup job runs on a push to the default branch only, so it is skipped on
/// every other event. A job that needs it must still run then, which takes a status function in
/// its condition; the other needs keep the success they had without one.
fn lookup_tolerant(needs: &[JobId]) -> Vec<String> {
    if !needs.iter().any(|need| need.as_str() == MERGE_GROUP_JOB) {
        return Vec::new();
    }
    std::iter::once(NOT_CANCELLED.to_owned())
        .chain(
            needs
                .iter()
                .filter(|need| need.as_str() != MERGE_GROUP_JOB)
                .map(|need| format!("needs.{need}.result == 'success'")),
        )
        .collect()
}
