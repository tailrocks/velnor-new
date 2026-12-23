// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_model::DRAFT_GUARD_STEP;

use crate::verdict_carry_world::{
    CARRIED, CARRY, MORE_POLLS, carry, job, jobs, jobs_route, one, real, real_running, run, runs,
    runs_route, scene, scene_with,
};

fn carry_step_running() -> String {
    let mut required = job(
        "Required",
        None,
        &[
            (CARRIED, Some("success")),
            (DRAFT_GUARD_STEP, None),
            (CARRY, None),
        ],
    );
    required["steps"][2]["status"] = json!("in_progress");
    jobs(&[job("rust-plan", Some("skipped"), &[]), required])
}

fn unfinished() -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", None, &[(DRAFT_GUARD_STEP, None), (CARRY, None)]),
    ])
}

fn draft_gate() -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job(
            "Required",
            Some("failure"),
            &[
                (DRAFT_GUARD_STEP, Some("failure")),
                (CARRY, Some("skipped")),
            ],
        ),
    ])
}

#[test]
fn a_run_whose_carry_step_is_running_is_a_carry_run_that_is_skipped_not_waited_for() {
    for id in [11, 21] {
        let carried = scene(
            vec![runs(&[run(10, "completed"), run(id, "in_progress")])],
            vec![
                one(10, real(Some("success"))),
                one(id, carry_step_running()),
            ],
        );
        assert_eq!(carried.code, Some(0), "{id}: {}", carried.output);
        assert!(
            carried.output.contains("runs/10"),
            "{id}: {}",
            carried.output
        );
        assert_eq!(carried.calls(&runs_route()), 1, "{id}");
    }
}

#[test]
fn a_run_that_only_waits_for_a_runner_to_carry_is_not_waited_for() {
    let queued =
        |plan: Option<&str>| jobs(&[job("rust-plan", plan, &[]), job("Required", None, &[])]);
    for id in [11, 21] {
        let over_green = |body: String| {
            scene(
                vec![runs(&[run(10, "completed"), run(id, "queued")])],
                vec![one(10, real(Some("success"))), one(id, body)],
            )
        };
        let carried = over_green(queued(Some("skipped")));
        assert_eq!(carried.code, Some(0), "{id}: {}", carried.output);
        assert_eq!(carried.calls(&runs_route()), 1, "{id}");
        for plan in [Some("success"), None] {
            let real = over_green(queued(plan));
            assert!(real.failed(), "{id}: {}", real.output);
            assert!(real.output.contains("still running"), "{}", real.output);
        }
    }
}

#[test]
fn a_run_that_looked_like_a_waiting_carry_and_ends_red_is_read_again() {
    let queued = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("Required", None, &[]),
    ]);
    let carried = scene_with(
        vec![
            runs(&[run(10, "in_progress"), run(21, "queued")]),
            runs(&[run(10, "completed"), run(21, "completed")]),
        ],
        vec![
            (10, vec![real_running(true), real(Some("success"))]),
            (21, vec![queued, draft_gate()]),
        ],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("runs/21"), "{}", carried.output);
}

#[test]
fn a_finished_run_listed_like_a_waiting_carry_is_read_again() {
    for (row, ending, decides, green) in [
        ("draft gate", draft_gate(), "runs/21", false),
        (
            "carry",
            carry(Some("success"), Some("success")),
            "runs/10",
            true,
        ),
    ] {
        let behind = jobs(&[
            job("rust-plan", Some("skipped"), &[]),
            job("Required", None, &[]),
        ]);
        let carried = scene_with(
            vec![runs(&[run(10, "completed"), run(21, "completed")])],
            vec![one(10, real(Some("success"))), (21, vec![behind, ending])],
            &MORE_POLLS,
        );
        let output = &carried.output;
        assert_eq!(carried.code == Some(0), green, "{row}: {output}");
        assert!(output.contains(decides), "{row}: {output}");
        assert_eq!(carried.calls(&jobs_route(21)), 2, "{row}");
    }
}

#[test]
fn a_run_with_a_carry_step_that_has_not_started_is_waited_for() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(21, "in_progress")])],
        vec![one(10, real(Some("success"))), one(21, unfinished())],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
}

#[test]
fn an_unfinished_run_is_read_on_every_poll_and_fails_closed_once_it_is_the_draft_gate() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(21, "in_progress")]),
            runs(&[run(10, "completed"), run(21, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (21, vec![unfinished(), draft_gate()]),
        ],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
    assert!(!carried.output.contains("runs/10"), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(21)), 2);
    assert_eq!(carried.calls(&jobs_route(10)), 0);
}
