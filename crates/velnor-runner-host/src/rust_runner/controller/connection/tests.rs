// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use super::{CLOSE_RETRY_BASE, CLOSE_RETRY_MAX, CloseBackoff, DEFAULT_BRANCH_TTL, DefaultBranch};

#[test]
fn the_default_branch_is_known_until_its_age_reaches_the_limit() {
    let fetched = Instant::now();
    let branch = DefaultBranch {
        name: "trunk".to_owned(),
        fetched,
    };
    assert_eq!(branch.known(fetched), Some("trunk"));
    assert_eq!(
        branch.known(fetched + DEFAULT_BRANCH_TTL.saturating_sub(Duration::from_secs(1))),
        Some("trunk"),
        "a default branch one second younger than the limit must still be served from the cache"
    );
    assert_eq!(
        branch.known(fetched + DEFAULT_BRANCH_TTL),
        None,
        "a default branch as old as the limit must be fetched again"
    );
}

#[test]
fn consecutive_failed_closes_back_off_exponentially_up_to_the_cap() {
    let now = Instant::now();
    let mut backoff = CloseBackoff::default();
    let waits: Vec<Duration> = (0..6)
        .map(|_| backoff.failed(now).saturating_duration_since(now))
        .collect();
    let expected: Vec<Duration> = [1_u32, 2, 4, 8, 12, 12]
        .iter()
        .map(|factor| CLOSE_RETRY_BASE * *factor)
        .collect();
    assert_eq!(waits, expected);
    assert_eq!(waits[5], CLOSE_RETRY_MAX);
}
