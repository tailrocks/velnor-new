// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_world::{
    BASE, Carried, PULL, REPOSITORY, Response, base_route, base_tip, carry_for, event_value,
    jobs_route, linked, ok, real, run, runs, runs_route, status, with,
};

const LIVE: &str = "5555555555555555555555555555555555555555";

fn carried_on(live: Vec<Response>, listed: Value, event: &Value) -> Carried {
    carry_for(
        vec![
            (runs_route(), vec![ok(runs(&[listed]))]),
            (jobs_route(10), vec![ok(real(Some("success")))]),
            (base_route(), live),
        ],
        &event.to_string(),
        &[],
    )
}

fn listing(base: &str) -> Value {
    with(
        run(10, "completed"),
        "pull_requests",
        json!([linked(PULL, base)]),
    )
}

#[test]
fn a_run_of_a_base_the_branch_has_left_is_not_carried_though_the_stored_base_still_names_it() {
    let event = event_value(PULL, REPOSITORY, BASE);
    let carried = carried_on(vec![ok(base_tip(LIVE))], listing(BASE), &event);
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("current tip of its base branch"),
        "{}",
        carried.output
    );
}

#[test]
fn a_run_of_the_live_base_is_carried_though_the_stored_base_is_older() {
    let event = event_value(PULL, REPOSITORY, BASE);
    let carried = carried_on(vec![ok(base_tip(LIVE))], listing(LIVE), &event);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&base_route()), 1);
}

#[test]
fn a_base_branch_that_cannot_be_read_or_is_not_a_commit_never_carries() {
    let event = event_value(PULL, REPOSITORY, BASE);
    for live in [
        status(404, base_tip(BASE)),
        ok("[]".to_owned()),
        ok(base_tip("main")),
    ] {
        let carried = carried_on(vec![live], listing(BASE), &event);
        assert!(carried.failed(), "{}", carried.output);
    }
}

#[test]
fn the_base_branch_is_looked_up_by_the_ref_of_the_event_with_each_segment_encoded() {
    let mut event = event_value(PULL, REPOSITORY, BASE);
    event["pull_request"]["base"]["ref"] = json!("release/1.x");
    let route = "/repos/owner/repo/git/ref/heads/release/1.x".to_owned();
    let carried = carry_for(
        vec![
            (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
            (jobs_route(10), vec![ok(real(Some("success")))]),
            (route.clone(), vec![ok(base_tip(BASE))]),
        ],
        &event.to_string(),
        &[],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&route), 1);
    assert_eq!(carried.calls(&base_route()), 0);
}

#[test]
fn an_event_without_a_base_ref_is_refused_before_any_request() {
    let mut event = event_value(PULL, REPOSITORY, BASE);
    for blank in [Value::Null, json!(""), json!("  ")] {
        event["pull_request"]["base"]["ref"] = blank;
        let carried = carried_on(vec![ok(base_tip(BASE))], run(10, "completed"), &event);
        assert!(carried.failed(), "{}", carried.output);
        assert!(carried.output.contains("base.ref"), "{}", carried.output);
        assert!(carried.requests.is_empty());
    }
}
