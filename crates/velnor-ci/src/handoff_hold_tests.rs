// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn the_hold_is_priced_at_its_slowest_polls_for_at_most_one_hour() {
    assert_eq!(hold_requests(0), 0);
    assert_eq!(hold_requests(20), 2 * 5);
    assert_eq!(hold_requests(340), 2 * 13);
}

#[test]
fn the_hold_polls_faster_while_many_requests_remain_and_slower_when_few_do() {
    let seconds = |remaining| hold_delay(remaining, 400, 0.0).as_secs();
    assert_eq!(seconds(Some(1000)), 15);
    assert_eq!(seconds(Some(700)), 60);
    assert_eq!(seconds(Some(400)), 60);
    assert_eq!(seconds(Some(399)), 300);
    assert_eq!(seconds(Some(0)), 300);
    assert_eq!(seconds(None), 60);
    assert_eq!(hold_delay(Some(1000), 400, 1.0), Duration::from_secs(20));
}

#[test]
fn the_hold_leaves_the_requests_that_another_hand_off_of_the_same_size_needs() {
    assert_eq!(hold_reserve(&[60]), 400);
    let twelve = [60; 12];
    assert!(hold_reserve(&twelve) >= required_requests(&twelve) + 100);
}

#[test]
fn the_hold_ends_at_the_later_of_its_own_minutes_and_the_minute_of_the_job() {
    let minutes = Duration::from_mins;
    assert_eq!(
        hold_ends_in(15, 355, minutes(5), Some(minutes(7))),
        minutes(348)
    );
    assert_eq!(
        hold_ends_in(15, 355, minutes(5), Some(minutes(350))),
        minutes(10)
    );
    assert_eq!(hold_ends_in(15, 355, minutes(5), None), minutes(10));
    assert_eq!(
        hold_ends_in(15, 355, minutes(15), Some(minutes(355))),
        Duration::ZERO
    );
}
