// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::verdict_carry::delays;

use crate::verdict_carry_world::{
    OWN, alone, carry, job, jobs, jobs_route, one, real, real_running, run, runs, runs_route,
    scene, scene_with, with,
};

const MORE_POLLS: [(&str, &str); 1] = [("VELNOR_CARRY_MAX_POLLS", "5")];

#[test]
fn a_real_run_without_a_required_job_yet_is_waited_for_and_its_result_carried() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "in_progress")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (11, vec![real_running(false), real(Some("success"))]),
        ],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
    assert_eq!(carried.calls(&jobs_route(11)), 2);
    assert_eq!(carried.calls(&jobs_route(10)), 0);
}

#[test]
fn a_real_required_job_whose_carry_step_is_still_pending_is_waited_for_not_taken_for_a_carry() {
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "in_progress")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (11, vec![real_running(true), real(Some("failure"))]),
        ],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
}

#[test]
fn a_real_run_that_never_finishes_fails_after_the_poll_cap_without_asking_for_a_label() {
    let carried = scene(
        vec![runs(&[run(11, "in_progress")])],
        vec![one(11, real_running(false))],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 4);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
    assert!(!carried.output.contains("ci:run"), "{}", carried.output);
}

#[test]
fn a_carry_run_in_progress_is_never_waited_for() {
    let running_carry = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job(
            "Required",
            None,
            &[(crate::verdict_carry_world::CARRY, None)],
        ),
    ]);
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(11, "in_progress")])],
        vec![one(10, real(Some("success"))), one(11, running_carry)],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 1);
}

#[test]
fn a_carry_run_whose_other_jobs_are_not_listed_yet_is_waited_for_until_it_is_one() {
    let queued_alone = jobs(&[job("Required", None, &[])]);
    let finished = carry(Some("success"), Some("success"));
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "in_progress")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (11, vec![queued_alone, finished]),
        ],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 2);
}

#[test]
fn our_own_run_and_younger_runs_are_never_read() {
    let carried = scene(
        vec![runs(&[
            run(10, "completed"),
            run(OWN + 3, "completed"),
            with(run(OWN, "in_progress"), "run_attempt", serde_json::json!(2)),
        ])],
        vec![
            one(10, real(Some("success"))),
            one(OWN + 3, real(Some("failure"))),
        ],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(OWN + 3)), 0);
    assert_eq!(carried.calls(&jobs_route(OWN)), 0);
}

#[test]
fn no_real_run_below_ours_fails_closed_and_names_the_ci_run_label() {
    let only_a_carry = scene(
        vec![runs(&[run(11, "completed")])],
        vec![one(11, carry(Some("success"), Some("success")))],
    );
    for carried in [
        scene(vec![runs(&[])], vec![]),
        scene(vec![runs(&[run(OWN, "in_progress")])], vec![]),
        only_a_carry,
    ] {
        assert!(carried.failed(), "{}", carried.output);
        assert!(carried.output.contains("ci:run"), "{}", carried.output);
    }
}

fn carries_then_real(count: u64) -> crate::verdict_carry_world::Carried {
    let mut listed = vec![run(10, "completed")];
    let mut bodies = vec![one(10, real(Some("success")))];
    for id in 11..11 + count {
        listed.push(run(id, "completed"));
        bodies.push(one(id, alone(Some("failure"), Some("failure"))));
    }
    scene_with(vec![runs(&listed)], bodies, &[("GITHUB_RUN_ID", "100")])
}

#[test]
fn thirty_carry_runs_are_skipped_and_the_next_run_is_examined() {
    let carried = carries_then_real(30);
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}

#[test]
fn a_thirty_first_carry_run_ends_the_search_closed() {
    let carried = carries_then_real(31);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("30"), "{}", carried.output);
}

#[test]
fn completed_runs_are_classified_once_across_polls() {
    let mut listed = vec![run(10, "in_progress")];
    let mut bodies = vec![(
        10,
        vec![
            real_running(true),
            real_running(true),
            real(Some("success")),
        ],
    )];
    for id in 11..16 {
        listed.push(run(id, "completed"));
        bodies.push(one(id, carry(Some("failure"), Some("failure"))));
    }
    let mut done = listed.clone();
    done[0] = run(10, "completed");
    let carried = scene_with(
        vec![runs(&listed), runs(&listed), runs(&done)],
        bodies,
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 3);
    assert_eq!(carried.calls(&jobs_route(10)), 3);
    for id in 11..16 {
        assert_eq!(carried.calls(&jobs_route(id)), 1, "{id}");
    }
}

#[test]
fn the_delay_between_polls_doubles_up_to_four_times_the_base_and_stays_within_twenty_minutes() {
    assert_eq!(delays(15).take(5).collect::<Vec<_>>(), [15, 30, 60, 60, 60]);
    assert!(delays(15).take(21).sum::<u64>() <= 1200);
    assert!(delays(15).take(100).all(|wait| wait <= 60));
    assert!(delays(0).take(10).all(|wait| wait == 0));
}
