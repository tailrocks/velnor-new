// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict_carry_world::{
    CARRY, HEAD, TOKEN, alone, carry, job, jobs, one, real, run, runs, runs_route, scene,
    started_at, with,
};
use crate::verdict_carry_world::{Carried, carry_with, status};

fn success_below() -> (u64, Vec<String>) {
    one(10, real(Some("success")))
}

fn carried_over_success(carry_jobs: String) -> Carried {
    scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![success_below(), one(11, carry_jobs)],
    )
}

#[test]
fn a_real_success_below_our_run_is_carried_by_authenticated_gets_of_the_head() {
    let carried = scene(vec![runs(&[run(10, "completed")])], vec![success_below()]);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.requests.len(), 2);
    let first = &carried.requests[0];
    assert_eq!(first.method, "GET");
    let (path, query) = first.target.split_once('?').unwrap_or_default();
    assert_eq!(path, runs_route());
    let query: Vec<&str> = query.split('&').collect();
    for pair in [
        format!("head_sha={HEAD}"),
        "event=pull_request".to_owned(),
        "per_page=100".to_owned(),
    ] {
        assert!(query.contains(&pair.as_str()), "{pair} in {query:?}");
    }
    assert_eq!(
        first.authorization.as_deref(),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert!(carried.requests[1].target.contains("filter=latest"));
}

#[test]
fn a_failed_carry_never_becomes_the_verdict_however_many_follow_a_real_success() {
    let failed = || carry(Some("failure"), Some("failure"));
    let carried = carried_over_success(failed());
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    let carried = scene(
        vec![runs(&[
            run(10, "completed"),
            run(11, "completed"),
            run(12, "completed"),
        ])],
        vec![success_below(), one(11, failed()), one(12, failed())],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_run_that_met_a_transient_error_leaves_no_verdict_behind() {
    let broken = carry_with(
        vec![(runs_route(), vec![status(502, "{}".to_owned())])],
        &[("GITHUB_RUN_ID", "12")],
    );
    assert!(broken.failed(), "{}", broken.output);
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(12, "completed")])],
        vec![
            success_below(),
            one(12, carry(Some("failure"), Some("failure"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_cancelled_required_job_without_a_ran_carry_step_is_a_real_failure() {
    let cancelled = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", Some("cancelled"), &[]),
    ]);
    let carried = carried_over_success(cancelled);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_required_job_listed_alone_and_cancelled_is_a_real_run_and_fails_closed() {
    let alone_cancelled = jobs(&[job("Required", Some("cancelled"), &[])]);
    let carried = carried_over_success(alone_cancelled);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_carry_step_that_concluded_marks_a_carry_whatever_it_concluded() {
    for step in ["failure", "cancelled", "timed_out"] {
        let carried = carried_over_success(alone(Some("failure"), Some(step)));
        assert_eq!(carried.code, Some(0), "{step}: {}", carried.output);
    }
}

#[test]
fn the_newest_real_run_decides() {
    let two = |older: &str, newer: &str| {
        scene(
            vec![runs(&[run(10, "completed"), run(11, "completed")])],
            vec![one(10, real(Some(older))), one(11, real(Some(newer)))],
        )
    };
    assert!(two("success", "failure").failed());
    assert_eq!(two("failure", "success").code, Some(0));
}

fn started(id: u64, minute: u64) -> serde_json::Value {
    with(
        run(id, "completed"),
        "run_started_at",
        json!(started_at(minute)),
    )
}

fn pair(first: (u64, u64, &str), second: (u64, u64, &str)) -> Carried {
    scene(
        vec![runs(&[
            started(first.0, first.1),
            started(second.0, second.1),
        ])],
        vec![
            one(first.0, real(Some(first.2))),
            one(second.0, real(Some(second.2))),
        ],
    )
}

#[test]
fn a_later_start_wins_whatever_the_ids() {
    assert!(pair((10, 5, "failure"), (11, 3, "success")).failed());
    assert!(pair((10, 3, "success"), (11, 5, "failure")).failed());
    assert_eq!(pair((10, 5, "success"), (11, 3, "failure")).code, Some(0));
}

#[test]
fn same_second_tie_with_different_conclusions_fails_closed() {
    assert!(pair((10, 4, "success"), (11, 4, "failure")).failed());
    assert!(pair((10, 4, "failure"), (11, 4, "success")).failed());
    assert_eq!(pair((10, 4, "success"), (11, 4, "success")).code, Some(0));
}

#[test]
fn a_later_re_run_of_an_older_real_run_wins() {
    let carried = scene(
        vec![runs(&[
            with(
                with(run(10, "completed"), "run_attempt", json!(2)),
                "run_started_at",
                json!(started_at(5)),
            ),
            started(30, 3),
        ])],
        vec![
            one(10, real(Some("failure"))),
            one(30, real(Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_newest_real_run_without_a_conclusion_fails_closed_over_an_older_success() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![success_below(), one(11, real(None))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn every_conclusion_but_success_of_the_newest_real_run_fails() {
    for conclusion in [
        "failure",
        "cancelled",
        "skipped",
        "neutral",
        "timed_out",
        "action_required",
    ] {
        let carried = scene(
            vec![runs(&[run(10, "completed"), run(11, "completed")])],
            vec![success_below(), one(11, real(Some(conclusion)))],
        );
        assert!(carried.failed(), "{conclusion}: {}", carried.output);
    }
}

#[test]
fn a_newest_real_run_without_a_required_job_fails_closed_over_an_older_success() {
    let planned = jobs(&[job("rust-plan", Some("success"), &[])]);
    let carried = carried_over_success(planned);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_real_run_whose_test_jobs_were_skipped_is_still_real() {
    let skipped_tests = |required: &str| {
        jobs(&[
            job("rust-plan", Some("success"), &[]),
            job("rust-test", Some("skipped"), &[]),
            job("Required", Some(required), &[(CARRY, Some("skipped"))]),
        ])
    };
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, real(Some("failure"))),
            one(11, skipped_tests("success")),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    let carried = carried_over_success(skipped_tests("failure"));
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_draft_style_run_without_a_ran_carry_step_is_real() {
    let draft = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job(
            "Required",
            Some("failure"),
            &[
                (
                    "Say why: CI is not requested on a draft pull request",
                    Some("success"),
                ),
                (
                    "Fail: CI is not requested on a draft pull request",
                    Some("failure"),
                ),
                (CARRY, Some("skipped")),
            ],
        ),
    ]);
    let carried = carried_over_success(draft);
    assert!(carried.failed(), "{}", carried.output);
}
