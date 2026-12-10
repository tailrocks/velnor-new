// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use crate::verdict::refused;
use crate::verdict_world::{HEAD, World, jobs, json_body, path};

#[test]
fn a_run_of_another_pull_request_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        json_body(&json!({"total_count": 1, "workflow_runs": [{
            "id": 100, "event": "pull_request", "status": "completed",
            "head_sha": HEAD, "pull_requests": [{"number": 8}]}]})),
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
            "head_sha": HEAD, "pull_requests": [{"number": 7}],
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
            "head_sha": HEAD, "pull_requests": null,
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
            "head_sha": HEAD, "pull_requests": [{"number": 7}, {"number": 8}],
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
