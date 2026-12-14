// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_world::{
    CARRY, carry, job, jobs, one, real, run, runs, scene, started_at, with,
};

fn again(value: Value) -> Value {
    with(value, "run_attempt", json!(2))
}

pub(crate) fn rerun(id: u64) -> Value {
    again(run(id, "completed"))
}

pub(crate) fn after_a_re_run(required: &str) -> String {
    jobs(&[
        again(job("rust-plan", Some("success"), &[])),
        again(job("Required", Some(required), &[(CARRY, Some("skipped"))])),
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
        again(job(
            "Required",
            Some("success"),
            &[(CARRY, Some("skipped"))],
        )),
    ]);
    let carried = scene(vec![runs(&[rerun(10)])], vec![one(10, partial)]);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_re_run_whose_required_job_is_of_an_older_attempt_is_not_carried() {
    let stale = jobs(&[
        again(job("rust-plan", Some("success"), &[])),
        job("Required", Some("success"), &[(CARRY, Some("skipped"))]),
    ]);
    let carried = scene(vec![runs(&[rerun(10)])], vec![one(10, stale)]);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("attempt"), "{}", carried.output);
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
fn a_re_run_beside_an_older_real_run_is_refused_because_the_order_cannot_be_proven() {
    let carried = scene(
        vec![runs(&[run(9, "completed"), rerun(10)])],
        vec![
            one(9, real(Some("failure"))),
            one(10, after_a_re_run("success")),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("re-run"), "{}", carried.output);
}
