// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_model::helper_gates::VERDICT_RECORD_HELPER;

use crate::verdict_carry_server::ok;
use crate::verdict_carry_world::{
    BASE, Carried, MORE_POLLS, PULL, RECORD, REPOSITORY, carry_for, event, event_value, job, jobs,
    jobs_route, linked, one, real, real_of, real_running, run, runs, runs_route, scene, scene_with,
    with,
};

const LATER: &str = "5555555555555555555555555555555555555555";

fn into(base_ref: &str, mut listed: Value) -> Value {
    listed["pull_requests"][0]["base"]["ref"] = json!(base_ref);
    listed
}

fn carried_into(base_ref: &str, body: String) -> Carried {
    let mut event = event_value(PULL, REPOSITORY, BASE);
    event["pull_request"]["base"]["ref"] = json!(base_ref);
    carry_for(
        vec![
            (
                runs_route(),
                vec![ok(runs(&[into(base_ref, run(10, "completed"))]))],
            ),
            (jobs_route(10), vec![ok(body)]),
        ],
        &event.to_string(),
        &[],
    )
}

fn over_green(newer: String) -> Carried {
    scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![one(10, real(Some("success"))), one(11, newer)],
    )
}

#[test]
fn a_green_run_is_carried_after_the_base_branch_moved_on() {
    let tip = json!({"ref": "refs/heads/main", "object": {"sha": LATER, "type": "commit"}});
    for listed in [BASE, LATER] {
        let run = with(
            run(10, "completed"),
            "pull_requests",
            json!([linked(PULL, listed)]),
        );
        let carried = carry_for(
            vec![
                (runs_route(), vec![ok(runs(&[run]))]),
                (jobs_route(10), vec![ok(real(Some("success")))]),
                (
                    "/repos/owner/repo/git/ref/heads/main".to_owned(),
                    vec![ok(tip.to_string())],
                ),
            ],
            &event(PULL, REPOSITORY, BASE),
            &[],
        );
        assert_eq!(carried.code, Some(0), "{listed}: {}", carried.output);
    }
}

#[test]
fn only_a_run_recorded_for_exactly_this_pull_request_and_base_branch_is_carried() {
    for (base_ref, record, green) in [
        ("main", RECORD, true),
        (
            "main",
            "Record the verdict for pull request 77 into main",
            false,
        ),
        (
            "main",
            "Record the verdict for pull request 7 into main-2",
            false,
        ),
        (
            "main",
            "Record the verdict for pull request 7 into Main",
            false,
        ),
        (
            "main",
            "Record the verdict for pull request 7 into release/1.x",
            false,
        ),
        (
            "release/1.x",
            "Record the verdict for pull request 7 into release/1.x",
            true,
        ),
    ] {
        let carried = carried_into(base_ref, real_of(record, Some("success")));
        assert_eq!(
            carried.code == Some(0),
            green,
            "{base_ref} {record}: {}",
            carried.output
        );
    }
}

#[test]
fn a_red_run_of_another_pull_request_or_base_does_not_hide_the_green_run_of_this_one() {
    for record in [
        "Record the verdict for pull request 8 into main",
        "Record the verdict for pull request 7 into release",
    ] {
        let carried = over_green(real_of(record, Some("failure")));
        assert_eq!(carried.code, Some(0), "{record}: {}", carried.output);
        assert!(carried.output.contains("runs/10"), "{}", carried.output);
    }
}

#[test]
fn a_red_run_whose_record_was_masked_is_not_taken_for_a_run_of_another_base() {
    for record in [
        "Record the verdict for pull request 7 into ***",
        "Record the verdict for pull request *** into main",
    ] {
        let carried = over_green(real_of(record, Some("failure")));
        assert!(carried.failed(), "{record}: {}", carried.output);
        assert!(carried.output.contains("runs/11"), "{}", carried.output);
    }
}

#[test]
fn a_green_run_of_another_pull_request_or_a_carry_does_not_hide_the_red_run_of_this_one() {
    for newer in [
        real_of(
            "Record the verdict for pull request 8 into main",
            Some("success"),
        ),
        crate::verdict_carry_world::carry(Some("success"), Some("success")),
    ] {
        let carried = scene(
            vec![runs(&[run(10, "completed"), run(11, "completed")])],
            vec![one(10, real(Some("failure"))), one(11, newer)],
        );
        assert!(carried.failed(), "{}", carried.output);
        assert!(carried.output.contains("runs/10"), "{}", carried.output);
    }
}

#[test]
fn a_green_run_without_exactly_one_record_is_not_carried_and_names_the_way_out() {
    let (major, minor, patch) = VERDICT_RECORD_HELPER.first();
    let generator = format!("velnor-gen {major}.{minor}.{patch} or later");
    let of = |steps: &[(&str, Option<&str>)]| {
        jobs(&[
            job("rust-plan", Some("success"), &[]),
            job("Required", Some("success"), steps),
        ])
    };
    let done = Some("success");
    for body in [
        of(&[]),
        of(&[(RECORD, done), (RECORD, done)]),
        of(&[("Record a verdict of no pull request", done)]),
    ] {
        let carried = over_green(body);
        assert!(carried.failed(), "{}", carried.output);
        assert!(
            carried.output.contains("close and reopen"),
            "{}",
            carried.output
        );
        assert!(carried.output.contains(&generator), "{}", carried.output);
    }
}

#[test]
fn a_run_without_a_record_below_a_newer_green_run_of_this_pull_request_does_not_block_it() {
    let unrecorded = jobs(&[job("Required", Some("cancelled"), &[])]);
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "completed")])],
        vec![one(10, unrecorded), one(11, real(Some("success")))],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_green_run_is_not_carried_once_the_pull_request_goes_into_another_base_branch() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "in_progress")]),
            runs(&[into("release", run(10, "completed"))]),
        ],
        vec![(10, vec![real_running(true), real(Some("success"))])],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("now goes into release"),
        "{}",
        carried.output
    );
}

#[test]
fn the_live_listing_of_other_pull_requests_is_no_evidence_for_or_against_a_run() {
    for listed in [json!(null), json!([]), json!([linked(PULL + 1, LATER)])] {
        let run = with(run(10, "completed"), "pull_requests", listed.clone());
        let carried = scene(vec![runs(&[run])], vec![one(10, real(Some("success")))]);
        assert_eq!(carried.code, Some(0), "{listed}: {}", carried.output);
    }
}

#[test]
fn an_event_without_a_base_ref_is_refused_before_any_request() {
    for blank in [Value::Null, json!(""), json!("  ")] {
        let mut event = event_value(PULL, REPOSITORY, BASE);
        event["pull_request"]["base"]["ref"] = blank;
        let carried = carry_for(
            vec![
                (runs_route(), vec![ok(runs(&[run(10, "completed")]))]),
                (jobs_route(10), vec![ok(real(Some("success")))]),
            ],
            &event.to_string(),
            &[],
        );
        assert!(carried.failed(), "{}", carried.output);
        assert!(carried.output.contains("base.ref"), "{}", carried.output);
        assert!(carried.requests.is_empty());
    }
}

#[test]
fn another_pull_request_of_the_same_head_into_another_base_does_not_block_the_carry() {
    let sibling = json!({"number": PULL + 1, "base": {"ref": "release", "sha": LATER}});
    let shared = with(
        run(10, "completed"),
        "pull_requests",
        json!([sibling, linked(PULL, BASE)]),
    );
    let carried = scene(vec![runs(&[shared])], vec![one(10, real(Some("success")))]);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}
