// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::{Cell, RefCell};
use std::time::Duration;

use serde_json::json;
use velnor_ci::github::{run_jobs_path, runs_path};
use velnor_ci::image_deploy::gate::{Request, Wait};

use super::image_gate::{Live, Run, at_tip, drive_on};
use super::support::{Recorded, each};
use super::{GREEN, GREEN_CI};
use crate::support::repo;

const OWN: u64 = 777;
const OWN_WORKFLOW: u64 = 9000;

fn only_the_gate_run() -> Recorded {
    at_tip(Recorded::new(), GREEN)
        .edit(&runs_path(&repo(), GREEN, 1), |runs| {
            let mut own = each(&mut runs["workflow_runs"])
                .find(|run| run["id"] == json!(GREEN_CI))
                .map_or(json!(null), |run| run.clone());
            own["id"] = json!(OWN);
            own["workflow_id"] = json!(OWN_WORKFLOW);
            own["status"] = json!("in_progress");
            runs["workflow_runs"] = json!([own]);
            runs["total_count"] = json!(1);
        })
        .set(
            run_jobs_path(&repo(), OWN, 1),
            json!({"total_count": 0, "jobs": []}),
        )
}

fn drive(first: &Recorded, then: &Recorded, total: u64, after: usize) -> Run {
    let live = Live(RefCell::new(first.0.clone()));
    let ignore = ["image-gate".to_owned()];
    let request = Request {
        sha: GREEN,
        require_tip: true,
        wait: Wait {
            total: Duration::from_secs(total),
            interval: Duration::from_secs(30),
        },
        run_id: Some(OWN),
        pr_only_checks: &[],
        verify_exemptions: false,
        ignore_jobs: &ignore,
        require_published: None,
        ask_once_until: None,
    };
    drive_on(
        &live,
        &request,
        &|count| {
            if count >= after {
                *live.0.borrow_mut() = then.0.clone();
            }
        },
        &Cell::new(Duration::ZERO),
    )
}

#[test]
fn a_push_run_that_is_not_listed_yet_is_waited_for_past_the_grace_for_checks_that_never_appeared() {
    let ci = at_tip(Recorded::new(), GREEN).green_run(|run| run["workflow_id"] = json!(1));
    let run = drive(&only_the_gate_run(), &ci, 2400, 6);
    assert!(
        run.outcome.is_ok_and(|outcome| outcome.ready),
        "{:?}",
        run.pauses
    );
    assert_eq!(run.pauses, [30, 45, 67, 101, 120, 120]);
}

#[test]
fn a_push_run_that_never_shows_up_fails_at_the_wait_and_names_the_missing_check() {
    let run = drive(&only_the_gate_run(), &only_the_gate_run(), 300, 99);
    let message = run.outcome.err().map(|error| error.to_string());
    assert!(
        message
            .as_deref()
            .is_some_and(|text| text.contains("not all green after 300 seconds")
                && text.contains("check Required has not started")),
        "{message:?}"
    );
}

fn another_workflow_finished() -> Recorded {
    at_tip(Recorded::new(), GREEN)
        .green_job("Required", |job| job["name"] = json!("Other"))
        .green_run(|run| run["workflow_id"] = json!(1))
}

#[test]
fn a_finished_unrelated_push_run_does_not_end_the_wait_for_a_producer_that_is_not_listed_yet() {
    let ci = at_tip(Recorded::new(), GREEN).green_run(|run| run["workflow_id"] = json!(1));
    let run = drive(&another_workflow_finished(), &ci, 2400, 6);
    assert!(
        run.outcome.is_ok_and(|outcome| outcome.ready),
        "{:?}",
        run.pauses
    );
    assert_eq!(run.pauses, [30, 45, 67, 101, 120, 120]);
}

#[test]
fn a_finished_unrelated_push_run_without_the_check_fails_at_the_wait_and_names_the_check() {
    let finished = another_workflow_finished();
    let run = drive(&finished, &finished, 300, 99);
    let message = run.outcome.err().map(|error| error.to_string());
    assert!(
        message
            .as_deref()
            .is_some_and(|text| text.contains("not all green after 300 seconds")
                && text.contains("check Required has not started")),
        "{message:?}"
    );
}

#[test]
fn a_required_check_that_concluded_skipped_still_fails_after_the_short_grace() {
    let skipped = at_tip(Recorded::new(), GREEN)
        .green_job("Required", |job| job["conclusion"] = json!("skipped"))
        .green_run(|run| run["workflow_id"] = json!(1));
    let run = drive(&skipped, &skipped, 2400, 99);
    let message = run.outcome.err().map(|error| error.to_string());
    assert!(
        message
            .as_deref()
            .is_some_and(|text| text.contains("it concluded skipped")),
        "{message:?}"
    );
    assert_eq!(run.pauses, [30, 45, 67]);
}
