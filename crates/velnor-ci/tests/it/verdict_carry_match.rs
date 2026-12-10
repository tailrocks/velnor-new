// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::verdict_carry_world::ok;
use crate::verdict_carry_world::{
    BASE, CARRY, Carried, PULL, REPOSITORY, carry, carry_for, event, job, jobs, jobs_route, linked,
    one, real, run, runs, runs_route, scene, started_at, with,
};

const OTHER_BASE: &str = "4444444444444444444444444444444444444444";

fn on(run: Value, pull: u64, base: &str) -> Value {
    with(run, "pull_requests", json!([linked(pull, base)]))
}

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
fn a_green_run_of_another_pull_request_on_the_same_head_is_not_carried() {
    let carried = scene(
        vec![runs(&[on(run(10, "completed"), PULL + 1, BASE)])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_newer_real_run_of_another_pull_request_fails_closed_over_an_older_green_run() {
    let carried = scene(
        vec![runs(&[
            run(10, "completed"),
            on(run(11, "completed"), PULL + 1, BASE),
        ])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("does not list this pull request"),
        "{}",
        carried.output
    );
}

#[test]
fn a_green_run_on_another_base_is_not_carried() {
    let carried = scene(
        vec![runs(&[on(run(10, "completed"), PULL, OTHER_BASE)])],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_run_that_names_no_base_or_no_pull_request_is_not_carried() {
    for linked in [json!([]), json!([{"number": PULL}])] {
        let carried = scene(
            vec![runs(&[with(run(10, "completed"), "pull_requests", linked)])],
            vec![one(10, real(Some("success")))],
        );
        assert!(carried.failed(), "{}", carried.output);
    }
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
fn a_fork_refusal_names_a_full_run_and_never_a_push_or_a_label() {
    let carried = carried_for(
        &event(PULL, "fork/repo", BASE),
        &[run(10, "completed")],
        vec![one(10, real(Some("success")))],
    );
    assert!(carried.failed(), "{}", carried.output);
    let output = carried.output.to_lowercase();
    assert!(output.contains("from a fork"), "{output}");
    assert!(output.contains("full run"), "{output}");
    for advice in ["push", "label", "ci:run"] {
        assert!(!output.contains(advice), "{advice}: {output}");
    }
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
        vec![runs(&[
            on(run(10, "completed"), PULL + 1, BASE),
            run(11, "completed"),
        ])],
        vec![
            one(10, real(Some("success"))),
            one(11, carry(Some("success"), Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("does not list this pull request"),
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
fn a_newer_run_with_a_null_pull_request_list_fails_closed_over_an_older_green_run() {
    let nulled = with(run(11, "completed"), "pull_requests", json!(null));
    let carried = scene(
        vec![runs(&[run(10, "completed"), nulled.clone()])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    let carried = scene(vec![runs(&[nulled])], vec![one(11, real(Some("success")))]);
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("push a commit"),
        "{}",
        carried.output
    );
}

#[test]
fn a_run_that_lists_this_pull_request_and_a_sibling_on_another_base_is_not_carried() {
    let sibling = || linked(PULL + 1, OTHER_BASE);
    for listed in [
        json!([linked(PULL, BASE), sibling()]),
        json!([sibling(), linked(PULL, BASE)]),
    ] {
        let both = with(run(10, "completed"), "pull_requests", listed);
        let carried = scene(vec![runs(&[both])], vec![one(10, real(Some("success")))]);
        assert!(carried.failed(), "{}", carried.output);
    }
}

#[test]
fn a_re_run_is_not_carried_because_the_base_it_tested_cannot_be_confirmed() {
    let rerun = with(run(10, "completed"), "run_attempt", json!(2));
    let carried = scene(vec![runs(&[rerun])], vec![one(10, real(Some("success")))]);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("re-run"), "{}", carried.output);
}

#[test]
fn a_green_re_run_is_not_carried_over_an_older_red_run() {
    let rerun = with(run(11, "completed"), "run_attempt", json!(2));
    let carried = scene(
        vec![runs(&[run(10, "completed"), rerun])],
        vec![
            one(10, real(Some("failure"))),
            one(11, real(Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("re-run"), "{}", carried.output);
}

#[test]
fn a_newer_run_that_lists_a_sibling_pull_request_is_not_skipped_in_favour_of_an_older_green_run() {
    let ambiguous = with(
        run(11, "completed"),
        "pull_requests",
        json!([linked(PULL, BASE), linked(PULL + 1, OTHER_BASE)]),
    );
    let carried = scene(
        vec![runs(&[run(10, "completed"), ambiguous])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("does not list this pull request"),
        "{}",
        carried.output
    );
}

#[test]
fn a_run_with_two_required_jobs_is_refused_whatever_their_order() {
    for pair in [["success", "failure"], ["failure", "success"]] {
        let doubled = jobs(&[
            job("rust-plan", Some("success"), &[]),
            job("Required", Some(pair[0]), &[(CARRY, Some("skipped"))]),
            job("Required", Some(pair[1]), &[(CARRY, Some("skipped"))]),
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
fn a_re_run_anywhere_in_the_listing_fails_closed_because_the_order_cannot_be_proven() {
    let rerun = with(
        with(run(10, "completed"), "run_attempt", json!(2)),
        "run_started_at",
        json!(started_at(1)),
    );
    let green = with(run(11, "completed"), "run_started_at", json!(started_at(5)));
    let carried = scene(
        vec![runs(&[rerun, green])],
        vec![
            one(10, real(Some("failure"))),
            one(11, real(Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("re-run"), "{}", carried.output);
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
    bare.as_object_mut()
        .map(|fields| fields.remove("run_attempt"));
    let carried = scene(vec![runs(&[bare])], vec![one(10, real(Some("success")))]);
    assert!(carried.failed(), "{}", carried.output);
}
