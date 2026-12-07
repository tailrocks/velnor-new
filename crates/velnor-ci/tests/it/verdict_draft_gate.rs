// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CARRY_VERDICT_STEP, DRAFT_GUARD_STEP};

use crate::verdict::refused;
use crate::verdict_carry_world::{job, jobs, one, real, run, runs, scene};
use crate::verdict_world::{Job, World, jobs as reuse_jobs, json_body, linked, listed, path};

fn carry_jobs(required: &str, steps: &[(&str, Option<&str>)]) -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", Some(required), steps),
    ])
}

fn draft_steps() -> [(&'static str, Option<&'static str>); 2] {
    [
        (DRAFT_GUARD_STEP, Some("failure")),
        (CARRY_VERDICT_STEP, Some("skipped")),
    ]
}

#[test]
fn a_red_run_that_skipped_every_other_job_without_the_draft_gate_is_not_skipped() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, real(Some("success"))),
            one(
                11,
                carry_jobs("failure", &[(CARRY_VERDICT_STEP, Some("skipped"))]),
            ),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
}

#[test]
fn a_red_run_whose_draft_gate_step_did_not_fail_is_not_skipped() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, real(Some("success"))),
            one(
                11,
                carry_jobs(
                    "failure",
                    &[
                        (DRAFT_GUARD_STEP, Some("skipped")),
                        (CARRY_VERDICT_STEP, Some("skipped")),
                    ],
                ),
            ),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
}

#[test]
fn a_run_that_the_draft_gate_failed_is_a_real_failure() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(10, real(Some("success"))),
            one(11, carry_jobs("failure", &draft_steps())),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
    assert!(!carried.output.contains("runs/10"), "{}", carried.output);
}

fn draft_gate_jobs() -> [Job<'static>; 2] {
    [
        ("rust-plan", "skipped", &[]),
        (
            "Required",
            "failure",
            &[
                (DRAFT_GUARD_STEP, "failure"),
                (CARRY_VERDICT_STEP, "skipped"),
            ],
        ),
    ]
}

fn reuse_world(newer: &[Job<'_>], status: &str) -> World {
    let mut world = World::new();
    let mut newest = listed(101, 1, &serde_json::json!([linked(7)]));
    newest["status"] = serde_json::json!(status);
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={}&event=pull_request&per_page=100",
            crate::verdict_world::HEAD
        )),
        json_body(&serde_json::json!({"total_count": 2, "workflow_runs": [
            listed(100, 1, &serde_json::json!([linked(7)])),
            newest,
        ]})),
    );
    world.routes.insert(
        path("/actions/runs/101/jobs?filter=latest&per_page=100&page=1"),
        reuse_jobs(newer),
    );
    world
}

#[test]
fn reuse_does_not_skip_a_red_run_without_the_draft_gate() {
    let world = reuse_world(
        &[
            ("rust-plan", "skipped", &[]),
            ("Required", "failure", &[(CARRY_VERDICT_STEP, "skipped")]),
        ],
        "completed",
    );
    refused(&world, "passed its Required check");
}

#[test]
fn reuse_does_not_skip_a_run_that_the_draft_gate_failed() {
    let world = reuse_world(&draft_gate_jobs(), "completed");
    refused(&world, "passed its Required check");
}

#[test]
fn an_unfinished_run_shaped_like_the_draft_gate_is_waited_for_by_the_carry() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(21, "in_progress")])],
        vec![
            one(10, real(Some("success"))),
            one(21, carry_jobs("failure", &draft_steps())),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
    assert!(!carried.output.contains("runs/10"), "{}", carried.output);
}

#[test]
fn reuse_refuses_while_a_newer_run_shaped_like_the_draft_gate_is_unfinished() {
    let world = reuse_world(&draft_gate_jobs(), "in_progress");
    refused(
        &world,
        "a newer run of this pull request has no verdict yet",
    );
}

#[test]
fn reuse_does_not_skip_a_real_cancelled_run_whose_carry_step_reports_cancelled() {
    let world = reuse_world(
        &[
            ("rust-plan", "cancelled", &[]),
            ("rust-lint", "success", &[]),
            (
                "Required",
                "cancelled",
                &[(CARRY_VERDICT_STEP, "cancelled")],
            ),
        ],
        "completed",
    );
    refused(&world, "passed its Required check");
}
