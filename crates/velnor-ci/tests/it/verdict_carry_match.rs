// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_server::ok;
use crate::verdict_carry_world::{
    BASE, Carried, PULL, RECORD, REPOSITORY, carry, carry_for, event, job, jobs, jobs_route, one,
    real, real_of, required, run, runs, runs_route, scene, with,
};

fn from(run: Value, repository: &str) -> Value {
    with(run, "head_repository", json!({"full_name": repository}))
}

fn carried_for(payload: &str, listing: &[Value], jobs: Vec<(u64, Vec<String>)>) -> Carried {
    let mut routes = vec![(runs_route(), vec![ok(runs(listing))])];
    routes.extend(
        jobs.into_iter()
            .map(|(id, bodies)| (jobs_route(id), bodies.into_iter().map(ok).collect())),
    );
    carry_for(routes, payload, &[])
}

fn ours() -> String {
    event(PULL, REPOSITORY, BASE)
}

#[test]
fn a_fork_run_is_not_carried_into_a_run_of_the_same_repository() {
    let carried = scene(
        vec![runs(&[from(run(10, "completed"), "fork/repo")])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_run_of_the_same_repository_is_not_carried_into_a_fork_run() {
    let carried = carried_for(
        &event(PULL, "fork/repo", BASE),
        &[run(10, "completed")],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_run_that_names_no_head_repository_is_not_carried() {
    let carried = scene(
        vec![runs(&[with(
            run(10, "completed"),
            "head_repository",
            json!(null),
        )])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn an_unlabeled_run_with_no_real_predecessor_of_its_own_fails_closed() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![
            one(
                10,
                real_of(
                    "Record the verdict for pull request 8 into main",
                    Some("success"),
                ),
            ),
            one(11, carry(Some("success"), Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("no real Required run"),
        "{}",
        carried.output
    );
}

#[test]
fn a_later_edit_or_label_of_the_same_pull_request_and_base_carries_the_real_verdict() {
    let carried = scene(
        vec![runs(&[
            run(10, "completed"),
            run(11, "completed"),
            run(12, "completed"),
        ])],
        vec![
            one(10, real(Some("success"))),
            one(11, carry(Some("success"), Some("success"))),
            one(12, carry(Some("success"), Some("success"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    let carried = carried_for(
        &ours(),
        &[run(10, "completed"), run(11, "completed")],
        vec![
            one(10, real(Some("failure"))),
            one(11, carry(Some("failure"), Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn the_repository_name_is_compared_without_regard_to_case() {
    let carried = carried_for(
        &event(PULL, "Owner/Repo", BASE),
        &[run(10, "completed")],
        vec![one(10, real(Some("success")))],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn an_event_that_names_no_pull_request_head_or_base_is_refused_before_any_request() {
    let payloads = [
        String::new(),
        "{}".to_owned(),
        json!({"pull_request": {"number": PULL, "head": {"repo": null}, "base": {"sha": BASE}}})
            .to_string(),
        json!({"pull_request": {"number": PULL, "head": {"repo": {"full_name": REPOSITORY}}, "base": {"sha": "main"}}})
            .to_string(),
    ];
    for payload in payloads {
        let carried = carry_for(
            vec![
                (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
                (jobs_route(10), vec![ok(real(Some("success")))]),
            ],
            &payload,
            &[],
        );
        assert!(carried.failed(), "{payload}: {}", carried.output);
        assert!(carried.requests.is_empty(), "{payload}");
    }
}

#[test]
fn a_run_with_two_required_jobs_is_refused_whatever_their_order() {
    for pair in [["success", "failure"], ["failure", "success"]] {
        let doubled = jobs(&[
            job("rust-plan", Some("success"), &[]),
            required(RECORD, Some(pair[0]), Some("skipped")),
            required(RECORD, Some(pair[1]), Some("skipped")),
        ]);
        let carried = scene(vec![runs(&[run(10, "completed")])], vec![one(10, doubled)]);
        assert!(carried.failed(), "{pair:?}: {}", carried.output);
        assert!(
            carried.output.contains("more than one"),
            "{}",
            carried.output
        );
    }
}

#[test]
fn a_start_time_that_is_not_a_utc_time_fails_closed() {
    let odd = with(run(10, "completed"), "run_started_at", json!("yesterday"));
    let carried = scene(vec![runs(&[odd])], vec![one(10, real(Some("success")))]);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_listing_without_run_attempt_fails_closed() {
    let mut bare = run(10, "completed");
    if let Some(fields) = bare.as_object_mut() {
        fields.remove("run_attempt");
    }
    let carried = scene(vec![runs(&[bare])], vec![one(10, real(Some("success")))]);
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_carry_run_without_a_start_time_never_changes_which_real_run_is_newest() {
    let unstarted = with(run(12, "completed"), "run_started_at", Value::Null);
    let carried = scene(
        vec![runs(&[
            run(10, "completed"),
            run(11, "completed"),
            unstarted,
        ])],
        vec![
            one(10, real(Some("failure"))),
            one(11, real(Some("success"))),
            one(12, carry(Some("success"), Some("success"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert!(carried.output.contains("runs/11"), "{}", carried.output);
}
