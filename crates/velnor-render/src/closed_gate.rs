// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{Gate, JobId, PlanFrom, PrRun, When};

use crate::gate::{Setup, admission as guarded, condition};

pub(crate) fn admission(
    when: When,
    gate: Option<&Gate>,
    pr: PrRun,
    needs: &[JobId],
    skip: Option<&PlanFrom>,
) -> String {
    match when {
        When::ClosedPullRequest => {
            condition(when, gate, Setup::Before, pr, &[], &[]).unwrap_or_default()
        }
        _ => guarded(when, gate, pr, needs, skip),
    }
}
