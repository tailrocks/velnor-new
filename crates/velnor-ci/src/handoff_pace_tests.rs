// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn seconds(waited: u64, remaining: Option<u64>) -> Vec<u64> {
    (0..7)
        .map(|round| paced_delay(round, Duration::from_secs(waited), remaining, 1.0).as_secs())
        .collect()
}

#[test]
fn polls_are_one_to_five_seconds_only_early_and_with_budget_to_spare() {
    assert_eq!(seconds(0, Some(500)), [1, 2, 3, 4, 5, 5, 5]);
    assert_eq!(seconds(119, Some(1000)), [1, 2, 3, 4, 5, 5, 5]);
    for (waited, remaining) in [(120, Some(1000)), (0, Some(499)), (0, None)] {
        assert_eq!(
            seconds(waited, remaining),
            [5, 10, 20, 40, 60, 60, 60],
            "{waited} {remaining:?}"
        );
    }
}
