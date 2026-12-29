// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::resolve_wire::zip_of;
use crate::verdict::refused;
use crate::verdict_world::{
    HEAD, PLAN, PULL_BASE, REPOSITORY, World, jobs, jobs_on, json_body, linked, listed, path,
    pull_of, recorded_on,
};

const EQUAL_TIME: &str = "2026-12-05T10:00:00Z";

fn listing(runs: &[Value]) -> Vec<u8> {
    json_body(&json!({"total_count": runs.len(), "workflow_runs": runs}))
}

fn serve(world: &mut World, runs: &[Value]) {
    world.routes.insert(
        path(&format!(
            "/actions/workflows/ci.yml/runs?head_sha={HEAD}&event=pull_request&per_page=100"
        )),
        listing(runs),
    );
}

fn jobs_route(run: u64) -> String {
    path(&format!(
        "/actions/runs/{run}/jobs?filter=latest&per_page=100&page=1"
    ))
}

fn reused(world: &World) {
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
}

#[test]
fn jobs_of_another_attempt_than_their_run_are_refused_though_the_verdict_names_that_attempt() {
    let mut world = World::new();
    world
        .routes
        .insert(jobs_route(100), jobs_on(&[("Required", "success", &[])], 2));
    world.routes.insert(
        path("/actions/artifacts/5000/zip"),
        zip_of(
            "verdict.json",
            recorded_on(&world.checkout, PLAN, 2).as_bytes(),
        ),
    );
    refused(&world, "of attempt 2");
}

#[test]
fn a_run_without_a_start_time_is_refused() {
    let mut world = World::new();
    let mut bare = listed(100, 1, &json!([linked(7)]));
    if let Some(fields) = bare.as_object_mut() {
        fields.remove("run_started_at");
    }
    serve(&mut world, &[bare]);
    refused(&world, "passed its Required check");
}

#[test]
fn a_same_second_tie_between_two_runs_of_this_pull_request_is_refused_by_the_reuse() {
    let mut world = World::new();
    let same = |id: u64| {
        let mut run = listed(id, 1, &json!([linked(7)]));
        run["run_started_at"] = json!(EQUAL_TIME);
        run
    };
    serve(&mut world, &[same(100), same(101)]);
    world
        .routes
        .insert(jobs_route(101), jobs(&[("Required", "failure", &[])]));
    refused(&world, "same time");
}

#[test]
fn a_re_run_of_an_unrelated_pull_request_does_not_block_a_run_of_this_one() {
    let mut world = World::new();
    serve(
        &mut world,
        &[
            listed(99, 2, &json!([linked(8)])),
            listed(100, 1, &json!([linked(7)])),
        ],
    );
    world
        .routes
        .insert(jobs_route(99), jobs(&[("Required", "failure", &[])]));
    reused(&world);
}

#[test]
fn a_head_sha_in_capitals_is_the_same_commit() {
    let mut world = World::new();
    world.routes.insert(
        path("/pulls/7"),
        pull_of(&HEAD.to_uppercase(), Some(REPOSITORY)),
    );
    reused(&world);
}

#[test]
fn a_run_of_the_same_number_in_another_base_repository_is_refused() {
    for url in [
        "https://api.github.com/repos/evil/other".to_owned(),
        format!("https://api.github.com/users/{REPOSITORY}"),
    ] {
        let mut world = World::new();
        let mut other = listed(100, 1, &json!([linked(7)]));
        other["pull_requests"][0]["base"]["repo"]["url"] = json!(url);
        serve(&mut world, &[other]);
        refused(&world, "does not list this pull request");
    }
}

#[test]
fn a_run_of_the_same_number_on_another_base_commit_is_refused() {
    let mut world = World::new();
    let mut other = listed(100, 1, &json!([linked(7)]));
    other["pull_requests"][0]["base"]["sha"] = json!("5".repeat(40));
    assert_ne!(other["pull_requests"][0]["base"]["sha"], json!(PULL_BASE));
    serve(&mut world, &[other]);
    refused(&world, "does not list this pull request");
}

fn with_repository(mut run: Value, repository: Option<&str>) -> Value {
    run["head_repository"] = repository.map_or(Value::Null, |name| json!({"full_name": name}));
    run
}

fn newer_over_green(newer: Value) -> World {
    let mut world = World::new();
    serve(&mut world, &[listed(100, 1, &json!([linked(7)])), newer]);
    world
        .routes
        .insert(jobs_route(101), jobs(&[("Required", "failure", &[])]));
    world
}

#[test]
fn a_newer_run_of_another_head_repository_is_filtered_before_the_newest_is_chosen() {
    let forked = with_repository(
        listed(101, 1, &json!([linked(7)])),
        Some("someone/velnor-new"),
    );
    reused(&newer_over_green(forked));
}

#[test]
fn a_newer_run_without_a_head_repository_fails_closed() {
    let unknown = with_repository(listed(101, 1, &json!([linked(7)])), None);
    refused(
        &newer_over_green(unknown),
        "does not list this pull request",
    );
}

#[test]
fn one_job_without_a_run_attempt_among_listed_jobs_refuses_the_reuse() {
    let mut world = World::new();
    world.routes.insert(
        jobs_route(100),
        json_body(&json!({"total_count": 2, "jobs": [
            {"id": 1, "name": "Required", "conclusion": "success", "run_attempt": 1,
             "created_at": "2026-11-20T00:00:00Z", "steps": []},
            {"id": 2, "name": "Alint", "conclusion": "success",
             "created_at": "2026-11-20T00:00:00Z", "steps": []}]})),
    );
    refused(&world, "missing field `run_attempt`");
}

#[test]
fn a_newer_run_with_an_empty_or_blank_head_repository_fails_closed() {
    for name in ["", "   "] {
        let unknown = with_repository(listed(101, 1, &json!([linked(7)])), Some(name));
        refused(
            &newer_over_green(unknown),
            "does not list this pull request",
        );
    }
}

#[test]
fn a_pull_request_sha_that_is_not_exactly_forty_hex_characters_is_refused() {
    for bad in [format!("{HEAD}a"), format!("g{}", &HEAD[1..])] {
        let mut world = World::new();
        world
            .routes
            .insert(path("/pulls/7"), pull_of(&bad, Some(REPOSITORY)));
        refused(&world, "commit sha");
    }
}
