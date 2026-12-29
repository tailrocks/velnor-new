// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict_carry_rerun::after_a_re_run;
use crate::verdict_carry_server::status;
use crate::verdict_carry_world::{
    CARRIED, CARRY, HEAD, MORE_POLLS, RECORD, TOKEN, carry, job, jobs, one, real, required, run,
    runs, runs_route, scene, started_at, with,
};
use crate::verdict_carry_world::{Carried, carry_with, scene_with};

const RENAMED_REQUIRED: &str = concat!(
    "${{ (github.event_name != 'pull_request' || (startsWith(github.ref, 'refs/pull/') && ",
    "github.event.pull_request.state != 'closed')) && 'Required' || 'Required (ignored event)' }}"
);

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
fn a_run_cancelled_before_required_started_counts_only_when_another_job_was_to_run() {
    let cancelled = |plan: &str| {
        jobs(&[
            job("rust-plan", Some(plan), &[]),
            job("Required", Some("cancelled"), &[]),
        ])
    };
    let carried = carried_over_success(cancelled("skipped"));
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    for plan in ["cancelled", "success"] {
        let real = carried_over_success(cancelled(plan));
        assert!(real.failed(), "{}", real.output);
        assert!(real.output.contains("was cancelled"), "{}", real.output);
        assert!(real.output.contains("re-run"), "{}", real.output);
    }
}

#[test]
fn a_required_job_that_failed_without_a_step_is_not_taken_for_a_waiting_carry() {
    let carried = carried_over_success(jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", Some("failure"), &[]),
    ]));
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("runs/11"), "{}", carried.output);
}

#[test]
fn a_newer_run_whose_required_job_was_skipped_does_not_hide_the_green_run() {
    let carried = carried_over_success(jobs(&[job("Required", Some("skipped"), &[])]));
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_newer_run_whose_unevaluated_required_job_name_was_skipped_does_not_hide_the_green_run() {
    let carried = carried_over_success(jobs(&[job(RENAMED_REQUIRED, Some("skipped"), &[])]));
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_newer_renamed_required_job_that_did_not_skip_fails_closed() {
    let carried = carried_over_success(jobs(&[job(RENAMED_REQUIRED, Some("failure"), &[])]));
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("unevaluated name"),
        "{}",
        carried.output
    );
    assert!(carried.output.contains("failure"), "{}", carried.output);
}

#[test]
fn a_finished_run_whose_renamed_required_job_lacks_a_conclusion_is_reread() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "completed")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (
                11,
                vec![
                    jobs(&[job(RENAMED_REQUIRED, None, &[])]),
                    jobs(&[job(RENAMED_REQUIRED, Some("skipped"), &[])]),
                ],
            ),
        ],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
}

#[test]
fn an_unfinished_run_whose_required_job_is_renamed_is_waited_for_not_settled() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "in_progress")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (
                11,
                vec![
                    jobs(&[job(RENAMED_REQUIRED, None, &[])]),
                    jobs(&[job(RENAMED_REQUIRED, Some("skipped"), &[])]),
                ],
            ),
        ],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
}

#[test]
fn the_unevaluated_required_name_matches_a_check_name_with_a_quote() {
    const CUSTOM: &str = "CI's check";
    let quoted = CUSTOM.replace('\'', "''");
    let renamed = format!("${{{{ false && '{quoted}' || '{quoted} (ignored event)' }}}}");
    let below = jobs(&[
        job("rust-plan", Some("success"), &[]),
        job(
            CUSTOM,
            Some("success"),
            &[(RECORD, Some("success")), (CARRY, Some("skipped"))],
        ),
    ]);
    let carried = scene_with(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, below),
            one(11, jobs(&[job(&renamed, Some("skipped"), &[])])),
        ],
        &[("VELNOR_REQUIRED_CHECK", CUSTOM)],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_required_job_listed_alone_and_cancelled_is_a_real_run_and_fails_closed() {
    let alone_cancelled = jobs(&[job("Required", Some("cancelled"), &[])]);
    let carried = carried_over_success(alone_cancelled);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn the_record_tells_a_cancelled_carry_from_a_cancelled_real_run() {
    let cancelled = |record: &str| {
        jobs(&[
            job("rust-plan", Some("skipped"), &[]),
            job("Required", Some("cancelled"), &[(record, Some("success"))]),
        ])
    };
    let carried = carried_over_success(cancelled(CARRIED));
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    let real = carried_over_success(cancelled(RECORD));
    assert!(real.failed(), "{}", real.output);
    assert!(real.output.contains("was cancelled"), "{}", real.output);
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
fn of_two_first_attempts_that_started_in_the_same_second_the_later_id_decides() {
    let green = pair((10, 4, "failure"), (11, 4, "success"));
    assert_eq!(green.code, Some(0), "{}", green.output);
    assert!(green.output.contains("runs/11"), "{}", green.output);
    assert!(pair((10, 4, "success"), (11, 4, "failure")).failed());
}

#[test]
fn a_re_run_that_started_after_a_newer_run_is_carried_only_when_both_are_green() {
    for (minute, again, newer, green) in [
        (5, "failure", "success", false),
        (5, "success", "failure", false),
        (3, "failure", "success", false),
        (5, "success", "success", true),
        (2, "failure", "success", true),
    ] {
        let rerun = with(started(10, minute), "run_attempt", json!(2));
        let carried = scene(
            vec![runs(&[rerun, started(30, 3)])],
            vec![one(10, after_a_re_run(again)), one(30, real(Some(newer)))],
        );
        assert_eq!(
            carried.code == Some(0),
            green,
            "{minute}: {}",
            carried.output
        );
    }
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
    let skipped_tests = |conclusion: &str| {
        jobs(&[
            job("rust-plan", Some("success"), &[]),
            job("rust-test", Some("skipped"), &[]),
            required(RECORD, Some(conclusion), Some("skipped")),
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
                (RECORD, Some("success")),
                (
                    "Say why: CI is not requested on a draft pull request",
                    Some("success"),
                ),
                (velnor_model::DRAFT_GUARD_STEP, Some("failure")),
                (CARRY, Some("skipped")),
            ],
        ),
    ]);
    let carried = carried_over_success(draft);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
}

#[test]
fn a_green_required_that_skipped_every_other_job_is_its_own_verdict_not_carried() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, real(Some("failure"))),
            one(
                11,
                jobs(&[
                    job("rust-plan", Some("skipped"), &[]),
                    required(RECORD, Some("success"), Some("skipped")),
                ]),
            ),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/11"), "{}", carried.output);
}
