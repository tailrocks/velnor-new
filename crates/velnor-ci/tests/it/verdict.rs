// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::{Value, json};
use velnor_ci::verdict::{Evidence, Refusal, RunEvidence, VerdictMatch, decide};

use crate::resolve_wire::zip_of;
use crate::verdict_world::{
    BASE, HEAD, PLAN, World, checkout, jobs, jobs_on, json_body, path, pull_of, recorded,
    recorded_on,
};

const RUN_URL: &str = "https://github.com/tailrocks/velnor-new/actions/runs/100";

pub(crate) fn refused(world: &World, reason: &str) {
    let result = world.run();
    assert_eq!(result.output.status.code(), Some(0), "{:?}", result.output);
    assert_eq!(result.outputs["reuse"], "false", "{}", result.stdout());
    assert_eq!(result.outputs["reuse_run"], "");
    assert_eq!(result.outputs["reused"], "");
    let stdout = result.stdout();
    let line = stdout
        .lines()
        .find(|line| line.starts_with("velnor: no verdict for this key ("))
        .unwrap_or_default();
    assert!(line.contains(reason), "{reason}: {stdout}");
}

fn artifact_zip(world: &mut World, bytes: Vec<u8>) {
    world
        .routes
        .insert(path("/actions/artifacts/5000/zip"), bytes);
}

fn recorded_with(world: &mut World, field: &str, value: Value) {
    let mut verdict: Value = serde_json::from_str(&recorded(&world.checkout, PLAN))
        .unwrap_or_else(|error| unreachable!("{error}"));
    verdict[field] = value;
    artifact_zip(
        world,
        zip_of("verdict.json", verdict.to_string().as_bytes()),
    );
}

#[test]
fn a_green_pull_request_run_with_equal_bound_inputs_is_reused() {
    let result = World::new().run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    assert_eq!(result.outputs["reuse_run"], RUN_URL);
    assert_eq!(result.reused(), ["lint-alint", "rust.format", "rust.test"]);
    assert!(
        result
            .stdout()
            .contains(&format!("velnor: reusing verdict of {RUN_URL}"))
    );
}

#[test]
fn the_queue_ref_ends_in_the_base_commit_and_the_pull_request_head_comes_from_the_pull_request() {
    assert_ne!(BASE, HEAD);
    let result = World::new().run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    for read in [
        path("/pulls/7"),
        path(&format!("/compare/{BASE}...{HEAD}?per_page=1")),
    ] {
        assert!(
            result.requests.contains(&read),
            "{read}: {:?}",
            result.requests
        );
    }
}

#[test]
fn only_what_the_pull_request_run_passed_is_reused() {
    let mut world = World::new();
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[
            ("Required", "success", &[]),
            (
                "rust",
                "success",
                &[("Format", "success"), ("Test", "skipped")],
            ),
            ("Alint", "skipped", &[]),
        ]),
    );
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    assert_eq!(result.reused(), ["rust.format"]);
}

#[test]
fn nothing_passed_means_nothing_is_reused() {
    let mut world = World::new();
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[
            ("Required", "success", &[]),
            ("rust", "success", &[("Test", "skipped")]),
        ]),
    );
    refused(&world, "no reusable step or job passed in that run");
}

#[test]
fn a_tree_other_than_the_pull_request_head_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!("/git/commits/{HEAD}")),
        json_body(&json!({"tree": {"sha": "f".repeat(40)}})),
    );
    refused(&world, "the pull request head has tree");
}

#[test]
fn a_pull_request_behind_the_queue_base_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path(&format!("/compare/{BASE}...{HEAD}?per_page=1")),
        json_body(&json!({"behind_by": 1})),
    );
    refused(&world, "the pull request head is 1 commits behind");
}

#[test]
fn a_default_branch_that_allows_force_pushes_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path("/rules/branches/main?per_page=100&page=1"),
        json_body(&json!([{"type": "merge_queue"}])),
    );
    refused(&world, "no active non_fast_forward rule");
}

#[test]
fn a_pull_request_from_a_fork_is_refused() {
    let mut world = World::new();
    world
        .routes
        .insert(path("/pulls/7"), pull_of(HEAD, Some("someone/velnor-new")));
    refused(&world, "the pull request is not from this repository");
}

#[test]
fn a_pull_request_from_a_fork_is_refused_before_any_run_job_or_artifact_is_read() {
    let mut world = World::new();
    world
        .routes
        .insert(path("/pulls/7"), pull_of(HEAD, Some("someone/velnor-new")));
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "false", "{}", result.stdout());
    assert!(
        result.requests.iter().all(|request| {
            !request.contains("/actions/")
                && !request.contains("/artifacts")
                && !request.contains("/compare")
        }),
        "{:?}",
        result.requests
    );
}

#[test]
fn a_run_whose_required_check_failed_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1"),
        jobs(&[("Required", "failure", &[]), ("Alint", "success", &[])]),
    );
    refused(&world, "passed its Required check");
}

#[test]
fn a_verdict_that_is_missing_or_unreadable_is_refused() {
    let mut missing = World::new();
    missing.routes.insert(
        path("/actions/runs/100/artifacts?per_page=100&page=1"),
        json_body(&json!({"total_count": 0, "artifacts": []})),
    );
    refused(&missing, "the run has no usable velnor-verdict");
    let mut garbage = World::new();
    artifact_zip(&mut garbage, zip_of("verdict.json", b"not json"));
    refused(&garbage, "the run has no usable velnor-verdict");
    let mut other_format = World::new();
    recorded_with(&mut other_format, "format", json!(1));
    refused(&other_format, "format 1 is not 3");
}

#[test]
fn a_verdict_of_another_tree_is_refused() {
    let mut world = World::new();
    let elsewhere = checkout("other content");
    artifact_zip(
        &mut world,
        zip_of("verdict.json", recorded(&elsewhere, PLAN).as_bytes()),
    );
    refused(&world, "the verdict is for another tree");
}

#[test]
fn every_bound_execution_input_must_match() {
    for (field, reason, value) in [
        ("workflow_sha256", "workflow_sha256", json!("a".repeat(64))),
        ("helper_version", "helper_version", json!("0.0.0")),
        ("config_digest", "config_digest", json!("b".repeat(64))),
    ] {
        let mut world = World::new();
        recorded_with(&mut world, field, value);
        refused(&world, reason);
    }
}

#[test]
fn a_format_two_verdict_is_refused() {
    let mut world = World::new();
    let legacy = json!({
        "format": 2,
        "attempt": 1,
        "tree": crate::verdict_world::tree(&world.checkout),
        "plan": serde_json::from_str::<Value>(PLAN).unwrap_or_default()
    });
    artifact_zip(
        &mut world,
        zip_of("verdict.json", legacy.to_string().as_bytes()),
    );
    refused(&world, "format 2 is not 3");
}

#[test]
fn a_verdict_of_another_plan_is_refused() {
    let mut world = World::new();
    world.plan = r#"{"rust_root_mode":"all","rust_root_tests":"run"}"#.to_owned();
    refused(&world, "the verdict is for another plan");
}

#[test]
fn anything_the_lookup_cannot_read_is_refused_without_failing_the_step() {
    let mut world = World::new();
    world.routes.remove(&path("/pulls/7"));
    refused(&world, "cannot read the pull request");
}

#[test]
fn an_event_other_than_merge_group_never_reuses() {
    for event in ["push", "pull_request", "Merge_Group"] {
        let mut other = World::new();
        other.event = event.to_owned();
        refused(&other, &format!("the event is {event}, not merge_group"));
    }
}

#[test]
fn a_queue_entry_is_judged_by_the_rules_of_its_own_target_branch() {
    let head_ref = format!("gh-readonly-queue/release/1.x/pr-7-{BASE}");
    let mut released = World::new();
    released
        .overrides
        .push(("VELNOR_MERGE_GROUP_HEAD_REF".to_owned(), head_ref.clone()));
    released.routes.insert(
        path("/rules/branches/release%2F1.x?per_page=100&page=1"),
        json_body(&json!([{"type": "non_fast_forward"}])),
    );
    released.routes.insert(
        path("/rules/branches/main?per_page=100&page=1"),
        json_body(&json!([])),
    );
    let result = released.run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    let mut open = World::new();
    open.overrides
        .push(("VELNOR_MERGE_GROUP_HEAD_REF".to_owned(), head_ref));
    open.routes.insert(
        path("/rules/branches/release%2F1.x?per_page=100&page=1"),
        json_body(&json!([])),
    );
    refused(&open, "release/1.x has no active non_fast_forward rule");
}

#[test]
fn a_verdict_of_another_attempt_than_the_jobs_of_the_run_is_refused() {
    let mut world = World::new();
    let bytes = zip_of(
        "verdict.json",
        recorded_on(&world.checkout, PLAN, 2).as_bytes(),
    );
    artifact_zip(&mut world, bytes);
    refused(
        &world,
        "the verdict is of attempt 2, the run's latest attempt is 1",
    );
}

fn jobs_route() -> String {
    path("/actions/runs/100/jobs?filter=latest&per_page=100&page=1")
}

#[test]
fn a_jobs_listing_without_run_attempt_is_refused() {
    let mut world = World::new();
    world.routes.insert(
        jobs_route(),
        json_body(&json!({"total_count": 1, "jobs": [
            {"id": 2, "name": "Alint", "conclusion": "success",
             "created_at": "2026-11-20T00:00:00Z", "steps": []}]})),
    );
    refused(&world, "missing field `run_attempt`");
}

#[test]
fn a_latest_attempt_of_zero_is_refused_even_for_a_verdict_of_attempt_zero() {
    let mut world = World::new();
    let mut verdict: Value = serde_json::from_str(&recorded(&world.checkout, PLAN))
        .unwrap_or_else(|error| unreachable!("{error}"));
    verdict["attempt"] = json!(0);
    artifact_zip(
        &mut world,
        zip_of("verdict.json", verdict.to_string().as_bytes()),
    );
    world.routes.insert(
        jobs_route(),
        jobs_on(
            &[("Alint", "success", &[]), ("Required", "success", &[])],
            0,
        ),
    );
    refused(&world, "of attempt 0 under its attempt 1");
}

#[test]
fn a_reused_job_with_two_steps_of_one_name_is_refused() {
    for second in ["skipped", "success"] {
        let mut world = World::new();
        world.routes.insert(
            jobs_route(),
            jobs(&[
                ("Required", "success", &[]),
                ("rust", "success", &[("Test", "success"), ("Test", second)]),
            ]),
        );
        refused(&world, "job rust has more than one step named Test");
    }
}

#[test]
fn a_repeated_step_name_in_a_job_nothing_reuses_changes_nothing() {
    let mut world = World::new();
    world.routes.insert(
        jobs_route(),
        jobs(&[
            ("Required", "success", &[]),
            ("Alint", "success", &[]),
            (
                "other",
                "success",
                &[("Test", "success"), ("Test", "skipped")],
            ),
        ]),
    );
    let result = world.run();
    assert_eq!(result.outputs["reuse"], "true", "{}", result.stdout());
    assert_eq!(result.reused(), ["lint-alint"]);
}

#[test]
fn record_writes_the_attempt_tree_and_plan_and_is_repeatable() {
    let world = World::new();
    let first = recorded(&world.checkout, PLAN);
    let again = recorded(&world.checkout, PLAN);
    assert_eq!(first, again);
    let parsed: serde_json::Value =
        serde_json::from_str(&first).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(parsed["format"], 3);
    assert_eq!(parsed["attempt"], 1);
    assert_eq!(parsed["tree"], crate::verdict_world::tree(&world.checkout));
    assert_eq!(parsed["plan"]["rust_root_mode"], "some");
    assert_eq!(parsed["workflow_sha256"].as_str().map(str::len), Some(64));
    assert_eq!(
        parsed["helper_version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(parsed["config_digest"].as_str().map(str::len), Some(64));
    assert!(parsed.get("runner").is_none());
    let temp = world.checkout.root().join("runner-temp/velnor-verdict");
    let files: Vec<_> = std::fs::read_dir(&temp)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(files, ["verdict.json"]);
}

#[test]
fn a_run_whose_jobs_report_no_attempt_is_refused_even_for_a_verdict_of_attempt_zero() {
    let own = VerdictMatch {
        format: 3,
        attempt: 0,
        tree: "tree".to_owned(),
        plan: BTreeMap::new(),
        workflow_sha256: "workflow".to_owned(),
        helper_version: "0.1.132".to_owned(),
        config_digest: "config".to_owned(),
    };
    let evidence = Evidence {
        same_repository: true,
        head_tree: "tree".to_owned(),
        behind_by: 0,
        target: "main".to_owned(),
        forbids_force_push: true,
        run: Some(RunEvidence {
            url: RUN_URL.to_owned(),
            jobs: Vec::new(),
            verdict: Ok(own.clone()),
        }),
    };
    assert_eq!(decide(&evidence, &own, &[]), Err(Refusal::NoAttempt));
}
