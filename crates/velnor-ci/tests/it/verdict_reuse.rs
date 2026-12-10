// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_model::{CARRY_VERDICT_STEP, DRAFT_GUARD_STEP};

use crate::verdict::refused;
use crate::verdict_world::{HEAD, World, jobs, json_body, linked, listed, path};

fn runs_key() -> String {
    path(&format!(
        "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
    ))
}

fn jobs_key(run: u64) -> String {
    path(&format!(
        "/actions/runs/{run}/jobs?filter=latest&per_page=100&page=1"
    ))
}

fn listing(runs: &[Value]) -> Vec<u8> {
    json_body(&json!({"total_count": runs.len(), "workflow_runs": runs}))
}

fn green_older() -> Value {
    listed(100, 1, &json!([linked(7)]))
}

fn newest(id: u64, status: &str) -> Value {
    let mut value = listed(id, 1, &json!([linked(7)]));
    value["status"] = json!(status);
    value
}

fn carry_step_ran_jobs() -> Vec<u8> {
    jobs(&[
        ("rust-plan", "skipped", &[]),
        ("Required", "success", &[(CARRY_VERDICT_STEP, "success")]),
    ])
}

fn draft_gate_jobs() -> Vec<u8> {
    jobs(&[
        ("rust-plan", "skipped", &[]),
        (
            "Required",
            "failure",
            &[
                (DRAFT_GUARD_STEP, "failure"),
                (CARRY_VERDICT_STEP, "skipped"),
            ],
        ),
    ])
}

#[test]
fn an_in_progress_newest_run_refuses_the_reuse_instead_of_handing_over_an_older_green_run() {
    let mut world = World::new();
    world.routes.insert(
        runs_key(),
        listing(&[green_older(), newest(101, "in_progress")]),
    );
    world.routes.insert(
        jobs_key(101),
        json_body(&json!({"total_count": 2, "jobs": [
            {"id": 9, "name": "rust-plan", "conclusion": "skipped", "run_attempt": 1,
             "created_at": "2026-11-20T00:00:00Z", "steps": []},
            {"id": 10, "name": "Required", "conclusion": null, "run_attempt": 1,
             "created_at": "2026-11-20T00:00:00Z",
             "steps": [{"name": DRAFT_GUARD_STEP, "conclusion": null}]},
        ]})),
    );
    refused(
        &world,
        "a newer run of this pull request has no verdict yet",
    );
}

#[test]
fn an_ambiguous_draft_gate_run_refuses_the_reuse() {
    let variants: [(&str, &str, Value); 5] = [
        (
            "an empty head repository",
            "head_repository",
            json!({"full_name": ""}),
        ),
        (
            "a blank head repository",
            "head_repository",
            json!({"full_name": " "}),
        ),
        ("a null head repository", "head_repository", Value::Null),
        ("no pull request", "pull_requests", json!([])),
        (
            "two pull requests",
            "pull_requests",
            json!([linked(7), linked(8)]),
        ),
    ];
    for (case, key, value) in variants {
        for shape in [draft_gate_jobs(), carry_step_ran_jobs()] {
            let mut ambiguous = newest(101, "completed");
            ambiguous[key] = value.clone();
            let mut world = World::new();
            world
                .routes
                .insert(runs_key(), listing(&[green_older(), ambiguous]));
            world.routes.insert(jobs_key(101), shape.clone());
            let result = world.run();
            assert_eq!(
                result.outputs["reuse"],
                "false",
                "{case}: {}",
                result.stdout()
            );
            assert_eq!(result.outputs["reuse_run"], "", "{case}");
            assert!(
                result.stdout().contains("does not list this pull request"),
                "{case}: {}",
                result.stdout()
            );
        }
    }
}

#[test]
fn a_cancelled_newest_run_refuses_the_reuse_instead_of_handing_over_an_older_green_run() {
    let mut world = World::new();
    world.routes.insert(
        runs_key(),
        listing(&[green_older(), newest(101, "completed")]),
    );
    world.routes.insert(
        jobs_key(101),
        jobs(&[
            ("rust-plan", "skipped", &[]),
            ("Required", "cancelled", &[(CARRY_VERDICT_STEP, "skipped")]),
        ]),
    );
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "false", "{}", result.stdout());
    assert_eq!(result.outputs["reuse_run"], "", "{}", result.stdout());
    assert!(
        result.stdout().contains("passed its Required check"),
        "{}",
        result.stdout()
    );
}

#[test]
fn a_run_whose_carry_step_is_running_is_a_carry_run_that_the_reuse_skips() {
    let mut world = World::new();
    world.routes.insert(
        runs_key(),
        listing(&[green_older(), newest(101, "in_progress")]),
    );
    world.routes.insert(
        jobs_key(101),
        json_body(&json!({"total_count": 2, "jobs": [
            {"id": 9, "name": "rust-plan", "conclusion": "skipped", "run_attempt": 1,
             "created_at": "2026-11-20T00:00:00Z", "steps": []},
            {"id": 10, "name": "Required", "conclusion": null, "run_attempt": 1,
             "created_at": "2026-11-20T00:00:00Z",
             "steps": [{"name": CARRY_VERDICT_STEP, "status": "in_progress", "conclusion": null}]},
        ]})),
    );
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    assert!(result.outputs["reuse_run"].ends_with("/100"));
}

#[test]
fn a_green_required_that_skipped_every_other_job_is_a_run_of_its_own_not_skipped() {
    let mut world = World::new();
    world.routes.insert(
        runs_key(),
        listing(&[green_older(), newest(101, "completed")]),
    );
    world.routes.insert(
        jobs_key(101),
        jobs(&[
            ("rust-plan", "skipped", &[]),
            ("Required", "success", &[(CARRY_VERDICT_STEP, "skipped")]),
        ]),
    );
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "false", "{}", result.stdout());
    assert!(
        result
            .stdout()
            .contains("no reusable step or job passed in that run"),
        "{}",
        result.stdout()
    );
}
