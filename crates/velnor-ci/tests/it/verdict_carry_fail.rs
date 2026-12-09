// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict_carry_world::ok;
use crate::verdict_carry_world::{
    HEAD, MERGE, carry_with, job, jobs_of, jobs_route, one, real, real_running, run, runs, runs_of,
    runs_route, scene, scene_with, status, with,
};

#[test]
fn a_listing_longer_than_one_page_of_runs_fails_closed() {
    let carried = scene(
        vec![runs_of(5, &[run(10, "completed")])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("one page lists"),
        "{}",
        carried.output
    );
}

#[test]
fn a_listing_longer_than_one_page_of_jobs_fails_closed() {
    let listed = jobs_of(5, &[job("Required", Some("success"), &[])]);
    let carried = scene(vec![runs(&[run(10, "completed")])], vec![one(10, listed)]);
    assert!(carried.failed(), "{}", carried.output);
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
fn an_error_during_a_poll_fails_closed_on_either_listing() {
    let waiting = runs(&[run(10, "in_progress")]);
    let more = [("VELNOR_CARRY_MAX_POLLS", "5")];
    let carried = carry_with(
        vec![
            (
                runs_route(),
                vec![ok(waiting.clone()), status(500, "{}".to_owned())],
            ),
            (jobs_route(10), vec![ok(real_running(false))]),
        ],
        &more,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
    let carried = carry_with(
        vec![
            (runs_route(), vec![ok(waiting)]),
            (
                jobs_route(10),
                vec![ok(real_running(false)), status(500, "{}".to_owned())],
            ),
        ],
        &more,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(10)), 2);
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

fn foreign_runs() -> Vec<(&'static str, serde_json::Value)> {
    let fork = json!({"full_name": "fork/repo"});
    let own = || run(11, "completed");
    vec![
        (
            "another pull request of the same head",
            with(own(), "pull_requests", json!([{"number": 8}])),
        ),
        (
            "a run shared with another pull request of the same head",
            with(
                own(),
                "pull_requests",
                json!([{"number": 7}, {"number": 8}]),
            ),
        ),
        (
            "a run listing another pull request before this one",
            with(
                own(),
                "pull_requests",
                json!([{"number": 8}, {"number": 7}]),
            ),
        ),
        (
            "a fork run, which GitHub lists with no pull request",
            with(
                with(own(), "head_repository", fork.clone()),
                "pull_requests",
                json!([]),
            ),
        ),
        (
            "a fork run that names this pull request",
            with(own(), "head_repository", fork),
        ),
        (
            "a run with no head repository",
            with(own(), "head_repository", json!(null)),
        ),
        (
            "a run linked to no pull request",
            with(own(), "pull_requests", json!([])),
        ),
    ]
}

#[test]
fn a_green_run_of_another_pull_request_or_a_fork_is_never_carried() {
    for (what, foreign) in foreign_runs() {
        let carried = scene(
            vec![runs(&[run(10, "completed"), foreign])],
            vec![
                one(10, real(Some("failure"))),
                one(11, real(Some("success"))),
            ],
        );
        assert!(carried.failed(), "{what}: {}", carried.output);
        assert_eq!(carried.calls(&jobs_route(11)), 0, "{what}");
    }
}

#[test]
fn a_green_foreign_run_alone_leaves_no_real_run_to_carry() {
    for (what, foreign) in foreign_runs() {
        let carried = scene(vec![runs(&[foreign])], vec![one(11, real(Some("success")))]);
        assert!(carried.failed(), "{what}: {}", carried.output);
        assert!(
            carried.output.contains("no real Required run"),
            "{what}: {}",
            carried.output
        );
    }
}

#[test]
fn a_failed_foreign_run_does_not_hide_the_real_success_of_this_pull_request() {
    for (what, foreign) in foreign_runs() {
        let carried = scene(
            vec![runs(&[run(10, "completed"), foreign])],
            vec![
                one(10, real(Some("success"))),
                one(11, real(Some("failure"))),
            ],
        );
        assert_eq!(carried.code, Some(0), "{what}: {}", carried.output);
    }
}

#[test]
fn a_pull_request_number_that_is_missing_or_not_a_number_is_refused_before_any_request() {
    for number in ["", "seven", "-7", "7.5"] {
        refused_before_any_request(&[("VELNOR_PULL_REQUEST_NUMBER", number)]);
    }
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
