// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::verdict_carry::{DEFAULT_MAX_POLLS, DEFAULT_POLL_SECONDS, delays};
use velnor_model::DRAFT_GUARD_STEP;

use crate::verdict_carry_world::{
    MORE_POLLS, OWN, carry, job, jobs, jobs_route, one, real, real_running, run, runs, runs_of,
    runs_route, scene, scene_with, with,
};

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
    assert!(
        carried
            .output
            .contains("run again when the real run has ended"),
        "{}",
        carried.output
    );
    assert!(!carried.output.contains("ci:run"), "{}", carried.output);
}

fn unfinished_carry() -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job(
            "Required",
            None,
            &[
                (DRAFT_GUARD_STEP, None),
                (crate::verdict_carry_world::CARRY, None),
            ],
        ),
    ])
}

#[test]
fn an_unfinished_run_is_never_the_draft_gate_newer_or_older_than_this_run() {
    for id in [11, 21] {
        let carried = scene(
            vec![runs(&[run(10, "completed"), run(id, "in_progress")])],
            vec![one(10, real(Some("success"))), one(id, unfinished_carry())],
        );
        assert!(carried.failed(), "{id}: {}", carried.output);
        assert!(
            carried.output.contains("still running"),
            "{id}: {}",
            carried.output
        );
        assert!(
            !carried.output.contains("succeeded"),
            "{id}: {}",
            carried.output
        );
        assert_eq!(carried.calls(&runs_route()), 4, "{id}");
        assert_eq!(carried.calls(&jobs_route(id)), 4, "{id}");
        assert_eq!(carried.calls(&jobs_route(10)), 0, "{id}");
    }
}

#[test]
fn an_older_unfinished_run_that_turns_red_without_the_draft_gate_is_not_carried() {
    let red = jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job(
            "Required",
            Some("failure"),
            &[
                (DRAFT_GUARD_STEP, Some("skipped")),
                (crate::verdict_carry_world::CARRY, Some("skipped")),
            ],
        ),
    ]);
    let carried = scene_with(
        vec![
            runs(&[run(10, "completed"), run(11, "in_progress")]),
            runs(&[run(10, "completed"), run(11, "completed")]),
        ],
        vec![
            one(10, real(Some("success"))),
            (11, vec![unfinished_carry(), red]),
        ],
        &MORE_POLLS,
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("is failure"), "{}", carried.output);
    assert!(!carried.output.contains("succeeded"), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(11)), 2);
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
fn our_own_run_is_never_read_and_a_younger_real_run_counts() {
    let own = with(run(OWN, "in_progress"), "run_attempt", serde_json::json!(2));
    let younger = |jobs: String| {
        scene(
            vec![runs(&[
                run(10, "completed"),
                run(OWN + 3, "completed"),
                own.clone(),
            ])],
            vec![one(10, real(Some("success"))), one(OWN + 3, jobs)],
        )
    };
    let failed = younger(real(Some("failure")));
    assert!(failed.failed(), "{}", failed.output);
    assert_eq!(failed.calls(&jobs_route(OWN)), 0);
    let carried = younger(carry(Some("failure"), Some("failure")));
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(OWN)), 0);
}

#[test]
fn a_re_run_of_an_old_ignored_run_cannot_carry_an_older_success_over_a_newer_real_failure() {
    let carried = scene_with(
        vec![runs(&[
            run(10, "completed"),
            run(OWN, "in_progress"),
            run(30, "completed"),
        ])],
        vec![
            one(10, real(Some("success"))),
            one(30, real(Some("failure"))),
        ],
        &[("GITHUB_RUN_ATTEMPT", "2")],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.output.contains("/runs/30"), "{}", carried.output);
}

#[test]
fn a_newer_real_failure_wins_on_the_first_attempt_too() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), run(30, "completed")])],
        vec![
            one(10, real(Some("success"))),
            one(30, real(Some("failure"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
}

#[test]
fn a_newer_real_run_still_in_progress_is_waited_for() {
    for (second, exit_zero) in [("success", true), ("failure", false)] {
        let carried = scene_with(
            vec![
                runs(&[run(10, "completed"), run(30, "in_progress")]),
                runs(&[run(10, "completed"), run(30, "completed")]),
            ],
            vec![
                one(10, real(Some("success"))),
                (30, vec![real_running(false), real(Some(second))]),
            ],
            &MORE_POLLS,
        );
        assert_eq!(carried.code == Some(0), exit_zero, "{}", carried.output);
        assert_eq!(carried.calls(&runs_route()), 2, "{second}");
    }
}

fn unstarted(id: u64, status: &str) -> serde_json::Value {
    with(run(id, status), "run_started_at", serde_json::Value::Null)
}

#[test]
fn a_real_run_without_a_start_time_is_waited_for() {
    for (second, exit_zero) in [("success", true), ("failure", false)] {
        let carried = scene_with(
            vec![
                runs(&[run(10, "completed"), unstarted(11, "queued")]),
                runs(&[run(10, "completed"), run(11, "completed")]),
            ],
            vec![
                one(10, real(Some("success"))),
                (11, vec![real_running(false), real(Some(second))]),
            ],
            &MORE_POLLS,
        );
        assert_eq!(carried.code == Some(0), exit_zero, "{}", carried.output);
        assert_eq!(carried.calls(&runs_route()), 2, "{second}");
    }
}

#[test]
fn a_completed_real_run_that_never_gets_a_start_time_fails_closed_after_the_cap() {
    let carried = scene(
        vec![runs(&[run(10, "completed"), unstarted(11, "completed")])],
        vec![
            one(10, real(Some("success"))),
            one(11, real(Some("success"))),
        ],
    );
    assert!(carried.failed(), "{}", carried.output);
    assert_eq!(carried.calls(&runs_route()), 4);
    assert!(
        carried.output.contains("still running"),
        "{}",
        carried.output
    );
}

#[test]
fn no_real_run_fails_closed_and_names_the_ci_run_label() {
    let only_a_carry = scene(
        vec![runs(&[run(11, "completed")])],
        vec![one(11, carry(Some("success"), Some("success")))],
    );
    let own_and_a_younger_carry = scene(
        vec![runs(&[run(OWN, "in_progress"), run(OWN + 3, "completed")])],
        vec![one(OWN + 3, carry(Some("success"), Some("success")))],
    );
    for carried in [
        scene(vec![runs(&[])], vec![]),
        own_and_a_younger_carry,
        only_a_carry,
    ] {
        assert!(carried.failed(), "{}", carried.output);
        assert!(carried.output.contains("ci:run"), "{}", carried.output);
    }
}

#[test]
fn the_real_run_below_more_carries_than_one_page_lists_is_carried() {
    let mut listed: Vec<_> = (11..131).rev().map(|id| run(id, "completed")).collect();
    listed.push(run(10, "completed"));
    for (conclusion, green) in [("success", true), ("failure", false)] {
        let mut bodies = vec![one(10, real(Some(conclusion)))];
        bodies.extend((11..131).map(|id| one(id, carry(Some("failure"), Some("failure")))));
        let carried = scene_with(
            vec![runs_of(121, &listed[..100]), runs_of(121, &listed[100..])],
            bodies,
            &[("GITHUB_RUN_ID", "200")],
        );
        assert_eq!(carried.code == Some(0), green, "{}", carried.output);
        assert!(carried.output.contains("runs/10"), "{}", carried.output);
    }
}

#[test]
fn a_real_run_that_is_not_listed_yet_is_waited_for() {
    let cancelled = real(Some("cancelled"));
    for (first, bodies) in [
        (vec![], vec![]),
        (vec![run(10, "completed")], vec![one(10, cancelled)]),
    ] {
        let mut then = first.clone();
        then.push(run(11, "completed"));
        let mut bodies = bodies;
        bodies.push(one(11, real(Some("success"))));
        let carried = scene_with(vec![runs(&first), runs(&then)], bodies, &MORE_POLLS);
        assert_eq!(carried.code, Some(0), "{}", carried.output);
        assert_eq!(carried.calls(&runs_route()), 2);
    }
}

#[test]
fn a_first_attempt_that_ended_before_its_required_job_is_listed_is_read_again() {
    let behind = jobs(&[job("rust-plan", Some("success"), &[])]);
    let carried = scene_with(
        vec![runs(&[run(10, "completed")])],
        vec![(10, vec![behind, real(Some("success"))])],
        &MORE_POLLS,
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
    assert_eq!(carried.calls(&jobs_route(10)), 2);
}

#[test]
fn a_commit_without_a_real_run_is_refused_long_before_the_poll_cap() {
    let carried = scene_with(vec![runs(&[])], vec![], &[("VELNOR_CARRY_MAX_POLLS", "50")]);
    assert!(carried.failed(), "{}", carried.output);
    assert!(carried.calls(&runs_route()) < 10, "{}", carried.output);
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
fn the_default_wait_stays_within_twenty_minutes() {
    let polls = usize::try_from(DEFAULT_MAX_POLLS).unwrap_or(usize::MAX);
    let seconds = delays(DEFAULT_POLL_SECONDS).take(polls).sum::<u64>();
    assert!((1140..=1200).contains(&seconds), "{seconds}");
    assert!(delays(0).take(10).all(|wait| wait == 0));
}

#[test]
fn listings_that_change_now_and_then_during_a_long_wait_do_not_add_up_to_a_refusal() {
    let mut listings = Vec::new();
    for _ in 0..6 {
        listings.push(runs_of(3, &[run(10, "in_progress")]));
        listings.push(runs_of(3, &[]));
        listings.push(runs(&[run(10, "in_progress")]));
    }
    listings.push(runs(&[run(10, "completed")]));
    let mut bodies = vec![real_running(true); 6];
    bodies.push(real(Some("success")));
    let carried = scene_with(
        listings,
        vec![(10, bodies)],
        &[("VELNOR_CARRY_MAX_POLLS", "50")],
    );
    assert_eq!(carried.code, Some(0), "{}", carried.output);
}
