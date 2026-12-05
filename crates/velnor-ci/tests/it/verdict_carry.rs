// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::verdict_carry_world::{
    HEAD, MERGE, OWN_ID, OWN_RUN, TOKEN, by, carry_listings, carry_with, done, listing, listing_of,
    ok, own, pending, route, route_of, status, without_conclusion,
};

#[test]
fn a_finished_success_is_carried_by_one_authenticated_get_of_the_head_commit() {
    let carried = carry_listings(vec![listing(&[done(1, 10, "success", 5), own()])], 3);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 1);
    let request = &carried.requests[0];
    assert_eq!(request.method, "GET");
    let (path, query) = request.target.split_once('?').unwrap_or_default();
    assert_eq!(path, route());
    let query: Vec<&str> = query.split('&').collect();
    for pair in ["check_name=Required", "filter=all", "per_page=100"] {
        assert!(query.contains(&pair), "{pair} in {query:?}");
    }
    assert_eq!(
        request.authorization.as_deref(),
        Some(format!("Bearer {TOKEN}").as_str())
    );
}

#[test]
fn a_newer_failure_wins_over_an_older_success() {
    let carried = carry_listings(
        vec![listing(&[
            done(1, 10, "success", 5),
            done(2, 11, "failure", 7),
            own(),
        ])],
        3,
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn an_earlier_attempt_of_this_run_never_shadows_a_real_success_finished_in_the_same_second() {
    let carried = carry_listings(
        vec![listing(&[
            done(1, 10, "failure", 5),
            done(2, 10, "success", 8),
            done(3, OWN_RUN, "failure", 8),
            pending(4, OWN_RUN, "in_progress", Some(20)),
        ])],
        3,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn no_finished_required_check_fails_closed_and_names_the_ci_run_label() {
    let earlier_attempt = listing(&[done(3, OWN_RUN, "success", 8), own()]);
    for body in [listing(&[]), listing(&[own()]), earlier_attempt] {
        let carried = carry_listings(vec![body.clone()], 3);
        assert!(carried.failed(), "{body}: {}", carried.output);
        assert!(carried.output.contains("ci:run"), "{}", carried.output);
    }
}

#[test]
fn a_check_of_another_app_is_not_a_verdict() {
    let foreign = by(done(2, 11, "failure", 7), Some("some-other-app"));
    let carried = carry_listings(
        vec![listing(&[done(1, 10, "success", 5), foreign, own()])],
        3,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("/actions/runs/10/"));
}

#[test]
fn a_check_without_an_app_is_ignored_and_a_listing_of_only_such_checks_fails_closed() {
    let anonymous = by(done(2, 11, "failure", 7), None);
    let carried = carry_listings(
        vec![listing(&[
            done(1, 10, "success", 5),
            anonymous.clone(),
            own(),
        ])],
        3,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    let alone = carry_listings(vec![listing(&[anonymous, own()])], 3);
    assert!(alone.failed(), "{}", alone.output);
    assert!(alone.output.contains("ci:run"), "{}", alone.output);
}

#[test]
fn a_success_of_another_workflow_of_the_same_app_on_the_head_is_the_documented_boundary() {
    let carried = carry_listings(
        vec![listing(&[
            done(1, 11, "failure", 3),
            done(2, 10, "success", 5),
            own(),
        ])],
        3,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_listing_longer_than_one_page_fails_closed() {
    let mut checks: Vec<_> = (1..100).map(|id| done(id, 10, "success", 5)).collect();
    checks.push(own());
    let carried = carry_listings(vec![listing_of(150, &checks)], 3);
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("one page lists"),
        "{}",
        carried.output
    );
}

#[test]
fn a_denied_or_missing_listing_never_carries_a_verdict_even_with_a_green_body() {
    for code in [403, 404] {
        let green = listing(&[done(1, 10, "success", 5), own()]);
        let carried = carry_with(vec![(route(), vec![status(code, green)])], &[]);
        assert!(carried.failed(), "{code}: {}", carried.output);
        assert_eq!(carried.requests.len(), 1, "{code}");
    }
}

#[test]
fn a_server_error_never_carries_a_verdict_even_with_a_green_body() {
    let green = listing(&[done(1, 10, "success", 5), own()]);
    let carried = carry_with(vec![(route(), vec![status(500, green)])], &[]);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn an_unreadable_answer_never_carries_a_verdict() {
    for body in ["{\"garbage", "{}", "[]", "null", "{\"check_runs\": []}"] {
        let carried = carry_with(vec![(route(), vec![ok(body.to_owned())])], &[]);
        assert!(carried.failed(), "{body}: {}", carried.output);
    }
}

#[test]
fn the_verdict_of_the_head_commit_is_carried_not_the_one_of_the_merge_commit() {
    let green = listing(&[done(1, 10, "success", 5), own()]);
    let red = listing(&[done(1, 10, "success", 5), done(2, 11, "failure", 7), own()]);
    let carried = carry_with(
        vec![
            (route_of(MERGE), vec![ok(green)]),
            (route_of(HEAD), vec![ok(red)]),
        ],
        &[],
    );
    assert!(carried.failed(), "{}", carried.output);
    for request in &carried.requests {
        assert!(
            request.target.starts_with(&route_of(HEAD)),
            "{}",
            request.target
        );
    }
}

#[test]
fn a_newest_check_that_did_not_succeed_fails_closed() {
    for conclusion in [
        Some("cancelled"),
        Some("skipped"),
        Some("neutral"),
        Some("timed_out"),
        Some("action_required"),
        None,
    ] {
        let newest = match conclusion {
            Some(text) => done(2, 11, text, 7),
            None => without_conclusion(done(2, 11, "success", 7)),
        };
        let carried = carry_listings(
            vec![listing(&[done(1, 10, "success", 3), newest, own()])],
            3,
        );
        assert!(carried.failed(), "{conclusion:?}: {}", carried.output);
    }
}

#[test]
fn a_running_older_check_is_waited_for_and_its_result_is_carried() {
    let failure = done(1, 10, "failure", 5);
    let running = pending(5, 11, "in_progress", Some(6));
    let carried = carry_listings(
        vec![
            listing(&[failure.clone(), running, own()]),
            listing(&[failure, done(5, 11, "success", 9), own()]),
        ],
        5,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
}

#[test]
fn a_check_that_never_finishes_fails_after_the_poll_cap_without_asking_for_a_label() {
    let running = pending(5, 11, "in_progress", Some(6));
    let carried = carry_listings(
        vec![listing(&[done(1, 10, "success", 3), running, own()])],
        3,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.requests.len(), 4);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
    assert!(!carried.output.contains("ci:run"), "{}", carried.output);
}

#[test]
fn a_younger_running_check_is_not_waited_for() {
    let younger = pending(OWN_ID + 10, 13, "in_progress", Some(25));
    let carried = carry_listings(
        vec![listing(&[done(1, 10, "success", 5), own(), younger])],
        3,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 1);
}

#[test]
fn a_running_check_older_than_the_newest_finished_one_is_still_waited_for() {
    let newest = done(4, 10, "success", 5);
    let running = pending(3, 11, "in_progress", Some(1));
    let carried = carry_listings(
        vec![
            listing(&[newest.clone(), running, own()]),
            listing(&[newest, done(3, 11, "failure", 9), own()]),
        ],
        5,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
}

#[test]
fn a_carry_that_failed_after_a_real_run_started_does_not_hide_that_run() {
    let older = done(1, 10, "failure", 2);
    let real = pending(5, 11, "in_progress", Some(3));
    let carry_failure = done(6, 12, "failure", 6);
    let carried = carry_listings(
        vec![
            listing(&[older.clone(), real, carry_failure.clone(), own()]),
            listing(&[older, done(5, 11, "success", 9), carry_failure, own()]),
        ],
        5,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
}

#[test]
fn a_queued_check_without_a_start_time_is_waited_for() {
    let older = done(1, 10, "failure", 5);
    let queued = pending(3, 11, "queued", None);
    let carried = carry_listings(
        vec![
            listing(&[older.clone(), queued, own()]),
            listing(&[older, done(3, 11, "success", 9), own()]),
        ],
        5,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
}

#[test]
fn an_error_during_a_poll_fails_closed() {
    let running = pending(5, 11, "in_progress", Some(6));
    let carried = carry_with(
        vec![(
            route(),
            vec![
                ok(listing(&[done(1, 10, "success", 3), running, own()])),
                status(500, "{}".to_owned()),
            ],
        )],
        &[("VELNOR_CARRY_MAX_POLLS", "5")],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
}

fn refused_before_any_request(settings: &[(&str, &str)]) {
    let green = listing(&[done(1, 10, "success", 5), own()]);
    let carried = carry_with(vec![(route(), vec![ok(green)])], settings);
    assert!(carried.failed(), "{settings:?}: {}", carried.output);
    assert!(carried.requests.is_empty(), "{settings:?}");
}

#[test]
fn a_head_sha_that_is_not_hex_is_refused_before_any_request() {
    let not_hex = format!("{}g", &HEAD[..39]);
    let slash = format!("{}/", &HEAD[..39]);
    for sha in [not_hex.as_str(), slash.as_str()] {
        refused_before_any_request(&[("VELNOR_HEAD_SHA", sha)]);
    }
}

#[test]
fn a_head_sha_shorter_than_forty_digits_is_refused_before_any_request() {
    refused_before_any_request(&[("VELNOR_HEAD_SHA", &HEAD[..39])]);
}

#[test]
fn a_poll_setting_that_is_not_a_number_is_refused_before_any_request() {
    refused_before_any_request(&[("VELNOR_CARRY_MAX_POLLS", "abc")]);
    refused_before_any_request(&[("VELNOR_CARRY_POLL_SECONDS", "abc")]);
}
