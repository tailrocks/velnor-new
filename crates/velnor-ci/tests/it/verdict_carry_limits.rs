// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use velnor_ci::verdict_carry::MAX_REQUESTS;

use crate::verdict_carry_server::{hanging, ok};
use crate::verdict_carry_world::{
    Carried, carry, carry_with, jobs_route, one, real, real_running, run, runs, runs_of,
    runs_route, scene_with,
};

#[test]
fn a_head_with_more_carries_than_the_request_budget_is_refused_within_it() {
    let mut listed: Vec<_> = (11..261).rev().map(|id| run(id, "completed")).collect();
    listed.push(run(10, "completed"));
    let mut bodies = vec![one(10, real(Some("success")))];
    bodies.extend((11..261).map(|id| one(id, carry(Some("failure"), Some("failure")))));
    let carried = scene_with(
        listed.chunks(100).map(|page| runs_of(251, page)).collect(),
        bodies,
        &[("GITHUB_RUN_ID", "300")],
    );
    refused_by_the_budget(&carried);
}

#[test]
fn the_request_budget_covers_all_polls_of_a_wait() {
    let carried = scene_with(
        vec![runs(&[run(10, "in_progress")])],
        vec![one(10, real_running(true))],
        &[("VELNOR_CARRY_MAX_POLLS", "500")],
    );
    refused_by_the_budget(&carried);
}

fn refused_by_the_budget(carried: &Carried) {
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("push a new commit"),
        "{}",
        carried.output
    );
    assert_eq!(
        carried.requests.len(),
        usize::try_from(MAX_REQUESTS).unwrap_or(0)
    );
}

#[test]
fn an_answer_that_never_comes_ends_with_the_time_limit() {
    let carried = carry_with(
        vec![
            (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
            (jobs_route(10), vec![hanging()]),
        ],
        &[
            ("VELNOR_CARRY_MAX_SECONDS", "1"),
            ("VELNOR_CARRY_MAX_POLLS", "50"),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("within 1 seconds"),
        "{}",
        carried.output
    );
    assert!(carried.took < Duration::from_secs(20), "{:?}", carried.took);
}

#[test]
fn no_wait_starts_that_would_pass_the_time_limit() {
    let carried = scene_with(
        vec![runs(&[run(10, "in_progress")])],
        vec![one(10, real_running(true))],
        &[
            ("VELNOR_CARRY_MAX_SECONDS", "1"),
            ("VELNOR_CARRY_POLL_SECONDS", "30"),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried
            .output
            .contains("run again when the real run has ended"),
        "{}",
        carried.output
    );
    assert!(carried.took < Duration::from_secs(20), "{:?}", carried.took);
}
