// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_server::ok;
use crate::verdict_carry_world::{
    BASE, Carried, HEAD, PULL, RECORD, REPOSITORY, carry_for, event_value, job, jobs, jobs_route,
    one, real, real_of, required, run, runs, runs_route, scene, scene_with, started_at, with,
};

const FORK: &str = "someone/fork";

fn green_ten() -> (Vec<String>, Vec<(u64, Vec<String>)>) {
    (
        vec![runs(&[run(10, "completed")])],
        vec![one(10, real(Some("success")))],
    )
}

fn carried_with_event(payload: &Value) -> Carried {
    carry_for(
        vec![
            (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
            (jobs_route(10), vec![ok(real(Some("success")))]),
        ],
        &payload.to_string(),
        &[],
    )
}

fn without(mut payload: Value, side: &str, field: &str) -> Value {
    if let Some(fields) = payload["pull_request"][side].as_object_mut() {
        fields.remove(field);
    }
    payload
}

#[test]
fn a_fork_pull_request_never_carries_even_from_a_run_of_the_same_fork() {
    let fork_run = with(
        run(10, "completed"),
        "head_repository",
        json!({"full_name": FORK}),
    );
    let carried = carry_for(
        vec![
            (runs_route(), vec![ok(runs(&[fork_run]))]),
            (jobs_route(10), vec![ok(real(Some("success")))]),
        ],
        &event_value(PULL, FORK, BASE).to_string(),
        &[],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("fork"), "{}", carried.output);
    assert!(carried.output.contains("real run"), "{}", carried.output);
    assert!(carried.requests.is_empty());
}

#[test]
fn an_event_head_sha_other_than_the_head_sha_is_refused_before_any_request() {
    let mut payload = event_value(PULL, REPOSITORY, BASE);
    payload["pull_request"]["head"]["sha"] = json!("9".repeat(40));
    let carried = carried_with_event(&payload);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("head.sha"), "{}", carried.output);
    assert!(carried.requests.is_empty());
}

#[test]
fn an_event_without_a_head_sha_or_a_base_repository_is_refused_before_any_request() {
    let base = event_value(PULL, REPOSITORY, BASE);
    for (payload, reason) in [
        (without(base.clone(), "head", "sha"), "missing field `sha`"),
        (without(base.clone(), "base", "repo"), "no base repository"),
        (
            with(base.clone(), "pull_request", json!({"number": PULL})),
            "missing field `head`",
        ),
    ] {
        let carried = carried_with_event(&payload);
        assert!(carried.failed(), "{payload}: {}", carried.output);
        assert!(
            carried.output.contains(reason),
            "{payload}: {}",
            carried.output
        );
        assert!(carried.requests.is_empty(), "{payload}");
    }
}

#[test]
fn an_event_sha_in_capitals_is_the_same_commit() {
    let mut payload = event_value(PULL, REPOSITORY, BASE);
    payload["pull_request"]["head"]["sha"] = json!(HEAD.to_uppercase());
    payload["pull_request"]["base"]["sha"] = json!(BASE.to_uppercase());
    let carried = carried_with_event(&payload);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_head_sha_setting_in_capitals_is_the_same_commit() {
    let (listing, jobs) = green_ten();
    let carried = scene_with(listing, jobs, &[("VELNOR_HEAD_SHA", &HEAD.to_uppercase())]);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_job_of_a_later_attempt_than_its_run_is_not_carried() {
    let other = jobs(&[
        job("rust-plan", Some("success"), &[]),
        with(
            required(RECORD, Some("success"), Some("skipped")),
            "run_attempt",
            json!(2),
        ),
    ]);
    let carried = scene(vec![runs(&[run(10, "completed")])], vec![one(10, other)]);
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
}

#[test]
fn a_job_without_a_run_attempt_is_not_carried() {
    let mut bare = job("Required", Some("success"), &[]);
    if let Some(fields) = bare.as_object_mut() {
        fields.remove("run_attempt");
    }
    let carried = scene(
        vec![runs(&[run(10, "completed")])],
        vec![one(10, jobs(&[bare]))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("run_attempt"), "{}", carried.output);
}

#[test]
fn a_re_run_of_an_unrelated_pull_request_does_not_block_a_run_of_this_one() {
    let unrelated = with(
        with(run(9, "completed"), "run_attempt", json!(2)),
        "run_started_at",
        json!(started_at(20)),
    );
    let foreign = "Record the verdict for pull request 8 into main";
    let carried = scene(
        vec![runs(&[unrelated, run(10, "completed")])],
        vec![
            one(9, real_of(foreign, Some("failure"))),
            one(10, real(Some("success"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_newer_run_of_another_head_repository_is_filtered_before_the_newest_is_chosen() {
    let forked = with(
        run(11, "completed"),
        "head_repository",
        json!({"full_name": FORK}),
    );
    let carried = scene(
        vec![runs(&[run(10, "completed"), forked])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("failure"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_newer_run_that_names_no_head_repository_fails_closed() {
    for repository in [
        json!(null),
        json!({"full_name": ""}),
        json!({"full_name": "   "}),
    ] {
        let unknown = with(run(11, "completed"), "head_repository", repository.clone());
        for conclusion in ["success", "failure"] {
            let carried = scene(
                vec![runs(&[run(10, "completed"), unknown.clone()])],
                vec![
                    one(10, real(Some("success"))),
                    one(11, real(Some(conclusion))),
                ],
            );
            assert!(carried.failed(), "{repository}: {}", carried.output);
            assert!(carried.output.contains("runs/11"), "{}", carried.output);
        }
    }
}

#[test]
fn a_sha_that_is_not_exactly_forty_hex_characters_is_refused_before_any_request() {
    let long = format!("{HEAD}a");
    let sixty_four = format!("{HEAD}{}", &HEAD[..24]);
    let short = HEAD[..39].to_owned();
    let odd = format!("g{}", &HEAD[1..]);
    for bad in [long, sixty_four, short, odd] {
        let (listing, jobs) = green_ten();
        let carried = scene_with(listing, jobs, &[("VELNOR_HEAD_SHA", &bad)]);
        assert!(carried.failed(), "{bad}: {}", carried.output);
        assert!(
            carried.output.contains("commit sha"),
            "{bad}: {}",
            carried.output
        );
        assert!(carried.requests.is_empty(), "{bad}");
        let mut payload = event_value(PULL, REPOSITORY, BASE);
        payload["pull_request"]["head"]["sha"] = json!(bad);
        let carried = carried_with_event(&payload);
        assert!(carried.failed(), "{bad}: {}", carried.output);
        assert!(
            carried.output.contains("commit sha"),
            "{bad}: {}",
            carried.output
        );
        assert!(carried.requests.is_empty(), "{bad}");
    }
}

#[test]
fn a_newer_run_whose_head_repository_name_is_padded_with_spaces_is_this_repository() {
    let padded = with(
        run(11, "completed"),
        "head_repository",
        json!({"full_name": format!(" {REPOSITORY} ")}),
    );
    let carried = scene(
        vec![runs(&[run(10, "completed"), padded])],
        vec![
            one(10, real(Some("failure"))),
            one(11, real(Some("success"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/11"), "{}", carried.output);
}

#[test]
fn an_owner_named_repos_is_told_from_its_repository() {
    let repository = "repos/velnor";
    let mut owned = run(10, "completed");
    owned["head_repository"] = json!({"full_name": repository});
    let mut payload = event_value(PULL, repository, BASE);
    payload["pull_request"]["base"]["repo"]["full_name"] = json!(repository);
    let carried = carry_for(
        vec![
            (
                format!("/repos/{repository}/actions/workflows/ci.yml/runs"),
                vec![ok(runs(&[owned]))],
            ),
            (
                format!("/repos/{repository}/actions/runs/10/jobs"),
                vec![ok(real(Some("success")))],
            ),
        ],
        &payload.to_string(),
        &[
            ("GITHUB_REPOSITORY", repository),
            (
                "GITHUB_WORKFLOW_REF",
                "repos/velnor/.github/workflows/ci.yml@refs/pull/7/merge",
            ),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/10"), "{}", carried.output);
}

#[test]
fn a_repository_url_with_an_empty_owner_is_not_owned() {
    let repository = "/velnor";
    let mut owned = run(10, "completed");
    owned["head_repository"] = json!({"full_name": repository});
    let mut payload = event_value(PULL, repository, BASE);
    payload["pull_request"]["base"]["repo"]["full_name"] = json!(repository);
    let carried = carry_for(
        vec![
            (
                format!("/repos/{repository}/actions/workflows/ci.yml/runs"),
                vec![ok(runs(&[owned]))],
            ),
            (
                format!("/repos/{repository}/actions/runs/10/jobs"),
                vec![ok(real(Some("success")))],
            ),
        ],
        &payload.to_string(),
        &[
            ("GITHUB_REPOSITORY", repository),
            (
                "GITHUB_WORKFLOW_REF",
                "/velnor/.github/workflows/ci.yml@refs/pull/7/merge",
            ),
        ],
    );
    assert_ne!(carried.code, Some(0), "{}", carried.output);
    assert!(!carried.output.contains("runs/10"), "{}", carried.output);
}
