// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict::refused;
use crate::verdict_world::{HEAD, Job, REPOSITORY, World, jobs, json_body, path};

#[test]
fn a_run_of_another_pull_request_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [{
            "id": 100, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": [{"number": 8}]}]})),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_run_from_another_head_repository_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [{
            "id": 100, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": [{"number": 7}],
            "head_repository": {"full_name": "someone/velnor-new"}}]})),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_run_with_a_null_pull_request_list_is_refused_as_unlinked_not_as_unreadable() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [{
            "id": 100, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": null,
            "head_repository": {"full_name": "tailrocks/velnor-new"}}]})),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_run_that_lists_a_sibling_pull_request_beside_this_one_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [{
            "id": 100, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": [{"number": 7}, {"number": 8}],
            "head_repository": {"full_name": "tailrocks/velnor-new"}}]})),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_run_with_two_required_jobs_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[("Required", "success", &[]), ("Required", "failure", &[])]),
    );
    refused(&world, "passed its Required check");
}

const NEWER: u64 = 101;

fn newer_over_green(newer: &serde_json::Value) -> World {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 2, "workflow_runs": [
            {"id": 100, "event": "pull_request", "status": "completed",
             "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": [{"number": 7}],
             "head_repository": {"full_name": REPOSITORY}},
            newer,
        ]})),
    );
    world.routes.insert(
        path(&format!(
            "/actions/runs/{NEWER}/jobs?filter=latest&per_page=100&page=1"
        )),
        jobs(&[("Required", "failure", &[])]),
    );
    world
}

fn newer(pull_requests: &serde_json::Value, attempt: u32) -> serde_json::Value {
    json!({"id": NEWER, "event": "pull_request", "status": "completed",
        "head_sha": HEAD, "pull_requests": pull_requests, "run_attempt": attempt, "run_started_at": "2026-12-05T10:02:00Z",
        "head_repository": {"full_name": REPOSITORY}})
}

#[test]
fn a_newer_red_run_of_this_pull_request_is_not_skipped_for_an_older_green_run() {
    refused(
        &newer_over_green(&newer(&json!([{"number": 7}]), 1)),
        "passed its Required check",
    );
}

#[test]
fn a_newer_red_run_with_an_ambiguous_list_is_not_skipped_for_an_older_green_run() {
    for listed in [
        json!([{"number": 7}, {"number": 8}]),
        json!(null),
        json!([]),
    ] {
        refused(
            &newer_over_green(&newer(&listed, 1)),
            "passed its Required check",
        );
    }
}

#[test]
fn a_newer_failing_re_run_is_not_skipped_for_an_older_green_run() {
    refused(
        &newer_over_green(&newer(&json!([{"number": 7}]), 2)),
        "is a re-run",
    );
}

#[test]
fn an_older_id_re_run_that_started_last_and_failed_is_not_skipped_for_a_newer_id_green_run() {
    let mut world = World::new();
    let listed = |id: u64, attempt: u32, started: &str| {
        json!({"id": id, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "run_attempt": attempt, "run_started_at": started,
            "pull_requests": [{"number": 7}],
            "head_repository": {"full_name": REPOSITORY}})
    };
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 2, "workflow_runs": [
            listed(100, 2, "2026-12-05T10:05:00Z"),
            listed(101, 1, "2026-12-05T10:01:00Z"),
        ]})),
    );
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[("Required", "failure", &[])]),
    );
    world.routes.insert(
        path("/actions/runs/101/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[("Required", "success", &[])]),
    );
    refused(&world, "is a re-run");
}

#[test]
fn a_run_listing_longer_than_one_page_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 101, "workflow_runs": [
            {"id": 100, "event": "pull_request", "status": "completed",
             "head_sha": HEAD, "run_attempt": 1, "run_started_at": "2026-12-05T10:00:00Z", "pull_requests": [{"number": 7}],
             "head_repository": {"full_name": REPOSITORY}}]})),
    );
    refused(&world, "one page lists 1");
}

#[test]
fn a_jobs_listing_that_fills_every_page_is_refused() {
    let mut world = World::new();
    let names: Vec<String> = (0..100).map(|n| format!("job-{n}")).collect();
    let listed: Vec<Job<'_>> = std::iter::once(("Required", "success", &[][..]))
        .chain(
            names
                .iter()
                .skip(1)
                .map(|name| (name.as_str(), "success", &[][..])),
        )
        .collect();
    for page in 1..=5 {
        world.routes.insert(
            path(&format!(
                "/actions/runs/100/jobs?filter=latest&per_page=100&page={page}"
            )),
            jobs(&listed),
        );
    }
    refused(&world, "500 jobs or more");
}

#[test]
fn a_completed_run_without_a_start_time_is_not_reused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [
            {"id": 100, "event": "pull_request", "status": "completed",
             "head_sha": HEAD, "run_attempt": 1, "pull_requests": [{"number": 7}],
             "head_repository": {"full_name": REPOSITORY}}]})),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_jobs_listing_shorter_than_its_total_count_is_refused() {
    let mut world = World::new();
    let listed = jobs(&[("Required", "success", &[])]);
    let mut body: serde_json::Value = serde_json::from_slice(&listed).unwrap_or_default();
    body["total_count"] = json!(3);
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        json_body(&body),
    );
    refused(&world, "has 3 jobs and the listing shows 1");
}
