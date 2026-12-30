// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use crate::handoff::poll_delay;

pub const EAGER_WINDOW: Duration = Duration::from_secs(120);
pub const EAGER_BUDGET_FLOOR: u64 = 500;
const EAGER_CEILING_SECONDS: u64 = 5;

#[must_use]
pub fn paced_delay(round: u32, waited: Duration, remaining: Option<u64>, jitter: f64) -> Duration {
    if waited < EAGER_WINDOW && remaining.is_some_and(|left| left >= EAGER_BUDGET_FLOOR) {
        Duration::from_secs(
            u64::from(round)
                .saturating_add(1)
                .min(EAGER_CEILING_SECONDS),
        )
    } else {
        poll_delay(round, jitter)
    }
}

#[cfg(test)]
#[path = "handoff_pace_tests.rs"]
mod tests;
