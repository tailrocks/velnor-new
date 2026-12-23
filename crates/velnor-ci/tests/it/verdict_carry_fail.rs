// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict_carry_server::{ok, status};
use crate::verdict_carry_world::{
    HEAD, MERGE, MORE_POLLS, RECORD, carry_with, job, jobs_of, jobs_route, one, real, required,
    run, runs, runs_of, runs_route, scene, scene_with, with,
};

#[test]
fn a_listing_of_runs_that_stays_incomplete_fails_closed() {
    let carried = scene(
        vec![runs_of(5, &[run(10, "completed")]), runs_of(5, &[])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(10)), 0);
}

#[test]
fn a_listing_longer_than_one_page_of_jobs_fails_closed() {
    for total in [5, 101] {
        let listed = jobs_of(total, &[job("Required", Some("success"), &[])]);
        let carried = scene(vec![runs(&[run(10, "completed")])], vec![one(10, listed)]);
        assert!(carried.failed(), "{}", carried.output);
        assert!(
            carried.output.contains("refusing incomplete jobs data"),
            "{}",
            carried.output
        );
        assert_eq!(carried.calls(&jobs_route(10)), 1);
    }
}

#[test]
fn a_full_carry_page_needs_an_empty_terminal_page() {
    let mut jobs = vec![required(RECORD, Some("success"), Some("skipped"))];
    jobs.extend((1..100).map(|index| job(&format!("job-{index}"), Some("success"), &[])));
    let first = jobs_of(100, &jobs);
    let complete = scene(
        vec![runs(&[run(10, "completed")])],
        vec![(10, vec![first.clone(), jobs_of(100, &[])])],
    );
    assert_eq!(complete.code, Some(0), "{}", complete.output);
    let extra = jobs_of(100, &[job("Required", Some("failure"), &[])]);
    let incomplete = scene(
        vec![runs(&[run(10, "completed")])],
        vec![(10, vec![first, extra])],
    );
    assert!(incomplete.failed(), "{}", incomplete.output);
    assert!(
        incomplete.output.contains("refusing incomplete jobs data"),
        "{}",
        incomplete.output
    );
}

#[test]
fn a_denied_or_missing_listing_never_carries_a_verdict_even_with_a_green_body() {
    let green_runs = runs(&[run(10, "completed")]);
    for code in [403, 404] {
        let carried = carry_with(
            vec![(runs_route(), vec![status(code, green_runs.clone())])],
            &[],
        );
        assert!(carried.failed(), "{code}: {}", carried.output);
        assert_eq!(carried.requests.len(), 1, "{code}");
        let carried = carry_with(
            vec![
                (runs_route(), vec![ok(green_runs.clone())]),
                (jobs_route(10), vec![status(code, real(Some("success")))]),
            ],
            &[],
        );
        assert!(carried.failed(), "{code}: {}", carried.output);
        assert_eq!(carried.requests.len(), 2, "{code}");
    }
}

#[test]
fn a_server_error_on_either_listing_never_carries_a_verdict() {
    let green_runs = runs(&[run(10, "completed")]);
    let carried = carry_with(
        vec![(runs_route(), vec![status(500, green_runs.clone())])],
        &[],
    );
    assert!(carried.failed(), "{}", carried.output);
    let carried = carry_with(
        vec![
            (runs_route(), vec![ok(green_runs)]),
            (jobs_route(10), vec![status(500, real(Some("success")))]),
        ],
        &[],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_passing_server_error_on_either_listing_only_costs_a_poll() {
    let listing = runs(&[run(10, "completed")]);
    for code in [500, 429] {
        for (conclusion, green) in [("success", true), ("failure", false)] {
            let broken = || status(code, "{}".to_owned());
            let carried = carry_with(
                vec![
                    (runs_route(), vec![broken(), ok(listing.clone())]),
                    (jobs_route(10), vec![broken(), ok(real(Some(conclusion)))]),
                ],
                &MORE_POLLS,
            );
            assert_eq!(carried.code == Some(0), green, "{code}: {}", carried.output);
            assert!(carried.output.contains("runs/10"), "{}", carried.output);
        }
    }
}

#[test]
fn an_unreadable_listing_never_carries_a_verdict() {
    for body in ["{\"garbage", "{}", "[]", "null", "{\"workflow_runs\": []}"] {
        let carried = carry_with(vec![(runs_route(), vec![ok(body.to_owned())])], &[]);
        assert!(carried.failed(), "{body}: {}", carried.output);
    }
    for body in ["{\"garbage", "{}", "[]", "null", "{\"jobs\": []}"] {
        let carried = scene(
            vec![runs(&[run(10, "completed")])],
            vec![one(10, body.to_owned())],
        );
        assert!(carried.failed(), "{body}: {}", carried.output);
    }
}

#[test]
fn only_the_runs_of_this_workflow_file_are_read() {
    let other = "/repos/owner/repo/actions/workflows/repository-checks.yml/runs".to_owned();
    let carried = carry_with(
        vec![
            (other, vec![ok(runs(&[run(11, "completed")]))]),
            (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
            (jobs_route(10), vec![ok(real(Some("failure")))]),
            (jobs_route(11), vec![ok(real(Some("success")))]),
        ],
        &[],
    );
    assert!(carried.failed(), "{}", carried.output);
    for request in &carried.requests {
        assert!(
            !request.target.contains("repository-checks"),
            "{}",
            request.target
        );
    }
}

#[test]
fn the_runs_of_the_head_are_asked_for_not_those_of_the_merge_commit() {
    let carried = scene(
        vec![runs(&[run(10, "completed")])],
        vec![one(10, real(Some("success")))],
    );
    for request in &carried.requests {
        assert!(!request.target.contains(MERGE), "{}", request.target);
    }
    assert!(
        carried.requests[0]
            .target
            .contains(&format!("head_sha={HEAD}"))
    );
}

#[test]
fn a_server_that_ignores_the_query_cannot_make_a_push_run_or_another_head_a_verdict() {
    let push = with(run(12, "completed"), "event", json!("push"));
    let elsewhere = with(run(11, "completed"), "head_sha", json!("b".repeat(40)));
    let carried = scene(
        vec![runs(&[run(10, "completed"), elsewhere, push])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("failure"))),
            one(12, real(Some("failure"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

fn refused_before_any_request(settings: &[(&str, &str)]) {
    let carried = scene_with(
        vec![runs(&[run(10, "completed")])],
        vec![one(10, real(Some("success")))],
        settings,
    );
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
    refused_before_any_request(&[("VELNOR_CARRY_MAX_SECONDS", "abc")]);
}

#[test]
fn a_workflow_that_is_not_of_this_repository_is_refused_before_any_request() {
    refused_before_any_request(&[("GITHUB_WORKFLOW_REF", "")]);
    refused_before_any_request(&[(
        "GITHUB_WORKFLOW_REF",
        "other/repo/.github/workflows/ci.yml@refs/pull/7/merge",
    )]);
    refused_before_any_request(&[("GITHUB_RUN_ID", "abc")]);
    for file in [".", ".."] {
        refused_before_any_request(&[(
            "GITHUB_WORKFLOW_REF",
            &format!("owner/repo/.github/workflows/{file}@refs/pull/7/merge"),
        )]);
    }
}

#[test]
fn a_run_listed_on_two_pages_does_not_hide_a_newer_red_run() {
    let (ten, eleven) = (run(10, "completed"), run(11, "completed"));
    let carried = scene(
        vec![
            runs_of(3, &[eleven.clone(), ten.clone()]),
            runs_of(3, std::slice::from_ref(&ten)),
            runs(&[run(12, "completed"), eleven, ten]),
        ],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("success"))),
            one(12, real(Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
}
