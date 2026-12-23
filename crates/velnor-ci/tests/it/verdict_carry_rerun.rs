// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_world::{
    MORE_POLLS, RECORD, carry, job, jobs, jobs_route, one, real, real_running, required, run, runs,
    scene, scene_with, started_at, with,
};

fn again(value: Value) -> Value {
    with(value, "run_attempt", json!(2))
}

pub(crate) fn rerun(id: u64) -> Value {
    again(run(id, "completed"))
}

pub(crate) fn after_a_re_run(conclusion: &str) -> String {
    jobs(&[
        again(job("rust-plan", Some("success"), &[])),
        again(required(RECORD, Some(conclusion), Some("skipped"))),
    ])
}

#[test]
fn a_lone_re_run_whose_required_job_passed_is_carried() {
    let carried = scene(
        vec![runs(&[rerun(10)])],
        vec![one(10, after_a_re_run("success"))],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/10"), "{}", carried.output);
}

#[test]
fn a_re_run_whose_required_job_failed_stays_failed() {
    let carried = scene(
        vec![runs(&[rerun(10)])],
        vec![one(10, after_a_re_run("failure"))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
}

#[test]
fn a_partial_re_run_leaves_the_jobs_it_skipped_at_their_first_attempt() {
    let partial = jobs(&[
        job("rust-plan", Some("success"), &[]),
        again(required(RECORD, Some("success"), Some("skipped"))),
    ]);
    let carried = scene(vec![runs(&[rerun(10)])], vec![one(10, partial)]);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_verdict_of_an_older_attempt_stands_only_when_every_job_run_again_passed() {
    for (again_job, stands) in [
        ("success", true),
        ("skipped", true),
        ("failure", false),
        ("cancelled", false),
    ] {
        let mixed = jobs(&[
            job("Advisory", Some("failure"), &[]),
            again(job("Cache", Some(again_job), &[])),
            required(RECORD, Some("success"), Some("skipped")),
        ]);
        let carried = scene(vec![runs(&[rerun(10)])], vec![one(10, mixed)]);
        assert_eq!(carried.code == Some(0), stands, "{}", carried.output);
    }
}

#[test]
fn carries_that_followed_a_re_run_do_not_hide_it() {
    let later = with(
        run(11, "completed"),
        "run_started_at",
        json!(started_at(20)),
    );
    let carried = scene(
        vec![runs(&[rerun(10), later])],
        vec![
            one(10, after_a_re_run("success")),
            one(11, carry(Some("success"), Some("success"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/10"), "{}", carried.output);
}

#[test]
fn a_green_re_run_supersedes_an_older_red_run_and_a_red_one_an_older_green_run() {
    for (older, newer, green) in [("failure", "success", true), ("success", "failure", false)] {
        let carried = scene(
            vec![runs(&[run(9, "completed"), rerun(10)])],
            vec![one(9, real(Some(older))), one(10, after_a_re_run(newer))],
        );
        assert_eq!(carried.code == Some(0), green, "{}", carried.output);
    }
}

#[test]
fn a_green_run_that_is_re_run_red_during_the_wait_is_read_again() {
    let nine = |status: &str| {
        again(with(
            run(9, status),
            "run_started_at",
            json!(started_at(20)),
        ))
    };
    let carried = scene_with(
        vec![
            runs(&[nine("in_progress"), run(10, "completed")]),
            runs(&[nine("completed"), rerun(10)]),
        ],
        vec![
            (9, vec![real_running(true), after_a_re_run("success")]),
            (10, vec![real(Some("success")), after_a_re_run("failure")]),
        ],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("runs/10"), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(10)), 2);
}

#[test]
fn a_re_run_that_has_no_start_time_yet_is_waited_for_beside_a_newer_green_run() {
    let queued = again(with(run(9, "queued"), "run_started_at", json!(null)));
    let carried = scene(
        vec![runs(&[queued, run(10, "completed")])],
        vec![one(9, real_running(false)), one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
}

#[test]
fn a_re_run_that_starts_between_the_two_listings_is_waited_for() {
    let started = jobs(&[again(job("rust-plan", None, &[]))]);
    let carried = scene_with(
        vec![runs(&[run(10, "completed")]), runs(&[rerun(10)])],
        vec![(10, vec![started, after_a_re_run("success")])],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(10)), 2);
}
