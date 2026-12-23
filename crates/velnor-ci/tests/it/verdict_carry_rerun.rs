// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_world::{
    CARRIED, MORE_POLLS, RECORD, carry, job, jobs, jobs_route, one, real, real_running, required,
    run, runs, runs_route, scene, scene_with, started_at, with,
};

fn again(value: Value) -> Value {
    with(value, "run_attempt", json!(2))
}

pub(crate) fn rerun(id: u64) -> Value {
    again(run(id, "completed"))
}

fn ended(run: Value, conclusion: &str) -> Value {
    with(run, "conclusion", json!(conclusion))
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

fn beside_a_job_run_again(older: &str) -> String {
    jobs(&[
        again(job("rust-plan", Some("success"), &[])),
        required(RECORD, Some(older), Some("skipped")),
    ])
}

fn without_its_required_job() -> String {
    jobs(&[again(job("rust-plan", Some("success"), &[]))])
}

fn with_an_open_required_job() -> String {
    jobs(&[
        again(job("rust-plan", Some("success"), &[])),
        again(job("Required", None, &[])),
    ])
}

#[test]
fn a_required_job_of_the_newest_attempt_decides_whatever_the_other_jobs_show() {
    let partial = jobs(&[
        job("Advisory", Some("failure"), &[]),
        again(required(RECORD, Some("success"), Some("skipped"))),
    ]);
    let carried = scene(
        vec![runs(&[ended(rerun(10), "failure")])],
        vec![one(10, partial)],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_finished_run_whose_required_job_stays_behind_is_never_carried() {
    for (row, conclusion, listed) in [
        ("red run", "failure", beside_a_job_run_again("success")),
        ("green run", "success", beside_a_job_run_again("success")),
        (
            "cancelled run",
            "cancelled",
            beside_a_job_run_again("success"),
        ),
        ("no job run again", "success", real(Some("success"))),
        ("no Required", "success", without_its_required_job()),
        ("open Required", "success", with_an_open_required_job()),
    ] {
        let carried = scene_with(
            vec![runs(&[ended(rerun(10), conclusion)])],
            vec![one(10, listed)],
            &[("VELNOR_CARRY_MAX_POLLS", "50")],
        );
        assert!(carried.failed(), "{row}: {}", carried.output);
        for named in ["re-run all jobs", "runs/10"] {
            assert!(carried.output.contains(named), "{row}: {}", carried.output);
        }
        let reads = carried.calls(&runs_route());
        assert!((2..10).contains(&reads), "{row}: {reads} reads");
    }
}

#[test]
fn a_re_run_whose_own_jobs_are_listed_late_is_decided_by_them() {
    for (row, first, late) in [
        (
            "green, then red",
            beside_a_job_run_again("success"),
            "failure",
        ),
        (
            "green, then green",
            beside_a_job_run_again("success"),
            "success",
        ),
        (
            "red, then green",
            beside_a_job_run_again("failure"),
            "success",
        ),
        (
            "no job run again, then red",
            real(Some("success")),
            "failure",
        ),
        (
            "no job run again, then green",
            real(Some("success")),
            "success",
        ),
        (
            "no Required, then red",
            without_its_required_job(),
            "failure",
        ),
        (
            "no Required, then green",
            without_its_required_job(),
            "success",
        ),
        (
            "open Required, then red",
            with_an_open_required_job(),
            "failure",
        ),
        (
            "open Required, then green",
            with_an_open_required_job(),
            "success",
        ),
    ] {
        let carried = scene_with(
            vec![runs(&[ended(rerun(10), late)])],
            vec![(10, vec![first, after_a_re_run(late)])],
            &MORE_POLLS,
        );
        assert_eq!(
            carried.code == Some(0),
            late == "success",
            "{row}: {}",
            carried.output
        );
        assert_eq!(carried.calls(&jobs_route(10)), 2, "{row}");
    }
}

#[test]
fn a_re_run_is_not_passed_over_by_the_jobs_of_its_older_attempt() {
    let kept: fn(Value) -> Value = |job| job;
    let cancelled = |plan: fn(Value) -> Value, own: fn(Value) -> Value| {
        jobs(&[
            plan(job("rust-plan", Some("skipped"), &[])),
            own(job("Required", Some("cancelled"), &[])),
        ])
    };
    for (row, first, own, conclusion, decides, said) in [
        (
            "one job run again, then red",
            cancelled(again, kept),
            after_a_re_run("failure"),
            "failure",
            "runs/10",
            "is failure",
        ),
        (
            "no job run again, then red",
            cancelled(kept, kept),
            after_a_re_run("failure"),
            "failure",
            "runs/10",
            "is failure",
        ),
        (
            "no job run again, then cancelled",
            cancelled(kept, kept),
            cancelled(again, again),
            "cancelled",
            "runs/10",
            "was cancelled",
        ),
    ] {
        let carried = scene_with(
            vec![runs(&[run(9, "completed"), ended(rerun(10), conclusion)])],
            vec![one(9, real(Some("success"))), (10, vec![first, own])],
            &MORE_POLLS,
        );
        let output = &carried.output;
        assert!(carried.failed(), "{row}: {output}");
        assert!(output.contains(decides), "{row}: {output}");
        assert!(output.contains(said), "{row}: {output}");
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

fn started_last(run: Value) -> Value {
    with(run, "run_started_at", json!(started_at(20)))
}

#[test]
fn a_run_that_is_re_run_red_during_the_wait_is_read_again() {
    let cancelled_first = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", Some("cancelled"), &[]),
    ]);
    for (row, first, listed_late) in [
        ("green, listed at once", real(Some("success")), false),
        ("green, listed late", real(Some("success")), true),
        ("cancelled, listed at once", cancelled_first.clone(), false),
        ("cancelled, listed late", cancelled_first, true),
    ] {
        let nine = |status: &str| started_last(again(run(9, status)));
        let mut listings = vec![runs(&[nine("in_progress"), run(10, "completed")])];
        if listed_late {
            listings.push(runs(&[nine("completed"), run(10, "completed")]));
        }
        listings.push(runs(&[nine("completed"), started_last(rerun(10))]));
        let carried = scene_with(
            listings,
            vec![
                (9, vec![real_running(true), after_a_re_run("success")]),
                (10, vec![first, after_a_re_run("failure")]),
            ],
            &MORE_POLLS,
        );
        let output = &carried.output;
        assert!(carried.failed(), "{row}: {output}");
        assert!(output.contains("is failure"), "{row}: {output}");
        assert!(output.contains("runs/10"), "{row}: {output}");
    }
}

fn of_attempt(attempt: u32, conclusion: &str) -> String {
    let at = |job| with(job, "run_attempt", json!(attempt));
    jobs(&[
        at(job("rust-plan", Some("success"), &[])),
        at(required(RECORD, Some(conclusion), Some("skipped"))),
    ])
}

#[test]
fn a_re_run_that_only_its_jobs_show_is_not_hidden_by_a_newer_green_run() {
    let cancelled = jobs(&[
        again(job("rust-plan", Some("skipped"), &[])),
        again(job("Required", Some("cancelled"), &[])),
    ]);
    let third = |run| started_last(with(run, "run_attempt", json!(3)));
    for (row, behind, caught_up, own, said) in [
        (
            "red",
            run(10, "completed"),
            Some(started_last(rerun(10))),
            of_attempt(2, "failure"),
            "is failure",
        ),
        (
            "green",
            run(10, "completed"),
            Some(started_last(rerun(10))),
            of_attempt(2, "success"),
            "succeeded",
        ),
        (
            "never listed",
            run(10, "completed"),
            None,
            of_attempt(2, "success"),
            "still running",
        ),
        (
            "cancelled before its first job",
            run(10, "completed"),
            Some(started_last(rerun(10))),
            cancelled,
            "was cancelled",
        ),
        (
            "red third attempt",
            rerun(10),
            Some(third(run(10, "completed"))),
            of_attempt(3, "failure"),
            "is failure",
        ),
    ] {
        let listings = std::iter::once(behind)
            .chain(caught_up)
            .map(|ten| runs(&[ten, run(11, "completed")]))
            .collect();
        let carried = scene(listings, vec![one(10, own), one(11, real(Some("success")))]);
        let output = &carried.output;
        assert_eq!(carried.code == Some(0), row == "green", "{row}: {output}");
        assert!(output.contains(said), "{row}: {output}");
        if row == "green" {
            assert_eq!(carried.calls(&runs_route()), 2, "{row}");
        } else {
            assert!(output.contains("runs/10"), "{row}: {output}");
        }
    }
}

#[test]
fn a_re_run_that_has_not_started_a_job_is_waited_for_above_an_older_green_run() {
    let not_started = jobs(&[
        again(job("rust-plan", Some("skipped"), &[])),
        again(job("Required", None, &[])),
    ]);
    let carried = scene(
        vec![runs(&[run(9, "completed"), again(run(10, "in_progress"))])],
        vec![one(9, real(Some("success"))), one(10, not_started)],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
}

#[test]
fn a_red_run_ends_the_wait_for_an_older_run_that_is_re_run() {
    let open = started_last(again(run(9, "in_progress")));
    let carried = scene(
        vec![runs(&[open, run(10, "completed")])],
        vec![one(9, real_running(true)), one(10, real(Some("failure")))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
    assert!(carried.output.contains("runs/10"), "{}", carried.output);
}

#[test]
fn a_re_run_carry_that_only_its_jobs_show_is_still_passed_over() {
    let carried_again = jobs(&[
        again(job("rust-plan", Some("skipped"), &[])),
        again(required(CARRIED, Some("failure"), Some("failure"))),
    ]);
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![one(10, real(Some("success"))), one(11, carried_again)],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 1);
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
