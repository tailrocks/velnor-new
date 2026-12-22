// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::{Cell, RefCell};
use std::time::Duration;

use serde_json::{Value, json};
use velnor_ci::github::{run_jobs_path, runs_path};
use velnor_ci::image_deploy::gate::{Request, Wait};

use super::image_gate::{Live, Moving, Run, at_tip, drive_on};
use super::support::Recorded;
use super::{AHEAD, GREEN, GREEN_CI};
use crate::support::repo;

const OWN: u64 = 777;
const OTHER: u64 = GREEN_CI + 1_000;
const NEWER_CI: u64 = GREEN_CI + 1;
const CI: &str = ".github/workflows/ci.yml";
const IMAGE: &str = ".github/workflows/image.yml";
const PUBLISH: &str = "image-svc-publish";

fn green() -> Recorded {
    at_tip(Recorded::new(), GREEN).green_run(|run| run["path"] = json!(CI))
}

fn ci_run(status: &str, conclusion: &Value) -> Recorded {
    green()
        .green_run(|run| {
            run["status"] = json!(status);
            run["conclusion"] = conclusion.clone();
        })
        .set(
            run_jobs_path(&repo(), GREEN_CI, 1),
            json!({"total_count": 0, "jobs": []}),
        )
}

fn cancelled() -> Recorded {
    ci_run("completed", &json!("cancelled"))
}

fn with_run(recorded: Recorded, id: u64, change: impl Fn(&mut Value), jobs: &[Value]) -> Recorded {
    recorded
        .edit(&runs_path(&repo(), GREEN, 1), |runs| {
            let mut added = json!({"id": id, "workflow_id": id, "event": "push", "status": "completed", "conclusion": "success", "head_branch": "main", "head_sha": GREEN, "head_repository": {"id": 1_390_620_900}, "path": CI});
            change(&mut added);
            let mut listed = runs["workflow_runs"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            listed.push(added);
            runs["total_count"] = json!(listed.len());
            runs["workflow_runs"] = Value::Array(listed);
        })
        .set(
            run_jobs_path(&repo(), id, 1),
            json!({"total_count": jobs.len(), "jobs": jobs}),
        )
}

fn without_ci_run(recorded: Recorded) -> Recorded {
    recorded.edit(&runs_path(&repo(), GREEN, 1), |runs| {
        let mut listed = runs["workflow_runs"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        listed.retain(|run| run["id"] != json!(GREEN_CI));
        runs["total_count"] = json!(listed.len());
        runs["workflow_runs"] = Value::Array(listed);
    })
}

fn with_gate_run(recorded: Recorded) -> Recorded {
    with_run(
        recorded,
        OWN,
        |run| {
            run["path"] = json!(IMAGE);
            run["status"] = json!("in_progress");
            run["conclusion"] = Value::Null;
        },
        &[json!({"id": 1, "name": "image-gate", "status": "in_progress", "conclusion": null})],
    )
}

fn drive(first: &Recorded, then: &Recorded, after: usize, published: Option<&str>) -> Run {
    let live = Live(RefCell::new(first.0.clone()));
    let ignore = ["image-gate".to_owned()];
    drive_on(
        &live,
        &request(&ignore, false, published),
        &|count| {
            if count >= after {
                *live.0.borrow_mut() = then.0.clone();
            }
        },
        &Cell::new(Duration::ZERO),
    )
}

fn request<'a>(ignore: &'a [String], tip: bool, published: Option<&'a str>) -> Request<'a> {
    Request {
        sha: GREEN,
        require_tip: tip,
        wait: Wait {
            total: Duration::from_mins(40),
            interval: Duration::from_secs(30),
        },
        run_id: Some(OWN),
        pr_only_checks: &[],
        verify_exemptions: false,
        ignore_jobs: ignore,
        require_published: published,
        ask_once_until: None,
    }
}

fn assert_waits_then_passes(case: &str, waiting: Recorded, then: Recorded) {
    let run = drive(&with_gate_run(waiting), &with_gate_run(then), 5, None);
    assert!(
        run.outcome.as_ref().is_ok_and(|outcome| outcome.ready),
        "{case}: {:?} {:?}",
        run.outcome,
        run.pauses
    );
    assert_eq!(run.pauses.len(), 5, "{case}");
}

#[test]
fn a_ci_run_that_ended_without_the_required_check_fails_the_gate_at_once() {
    let other_job_only = green()
        .green_run(|run| run["conclusion"] = json!("cancelled"))
        .green_job("Required", |job| job["name"] = json!("Plan"));
    let cases = [
        ("cancelled", cancelled()),
        ("failure", ci_run("completed", &json!("failure"))),
        (
            "startup_failure",
            ci_run("completed", &json!("startup_failure")),
        ),
        ("cancelled", other_job_only),
    ];
    for (conclusion, recorded) in cases {
        let recorded = with_gate_run(recorded);
        let run = drive(&recorded, &recorded, 99, None);
        let message = run.outcome.err().map(|error| error.to_string());
        assert!(
            message
                .as_deref()
                .is_some_and(|text| text.contains(&format!(
                    "ended ({conclusion}) without the required check Required"
                ))),
            "{message:?}"
        );
        assert_eq!(run.pauses, Vec::<u64>::new(), "{conclusion}");
    }
}

#[test]
fn an_unfinished_ci_run_is_waited_for() {
    for status in ["queued", "in_progress"] {
        assert_waits_then_passes(status, ci_run(status, &Value::Null), green());
    }
}

#[test]
fn a_successful_ci_run_whose_jobs_are_not_listed_yet_is_waited_for() {
    assert_waits_then_passes("success", ci_run("completed", &json!("success")), green());
}

#[test]
fn the_newest_ci_run_decides_whether_the_check_can_still_come() {
    let newer = |run: &mut Value| {
        run["conclusion"] = json!("success");
    };
    let listed_last = with_run(cancelled(), NEWER_CI, newer, &[]);
    let listed_first =
        with_run(cancelled(), NEWER_CI, newer, &[]).edit(&runs_path(&repo(), GREEN, 1), |runs| {
            if let Some(list) = runs["workflow_runs"].as_array_mut() {
                list.reverse();
            }
        });
    for recorded in [listed_last, listed_first] {
        assert_waits_then_passes("newer success", recorded, green());
    }
}

#[test]
fn another_unfinished_push_run_is_waited_for_although_ci_was_cancelled() {
    let busy = with_run(
        cancelled(),
        OTHER,
        |run| {
            run["path"] = json!(".github/workflows/other.yml");
            run["status"] = json!("in_progress");
            run["conclusion"] = Value::Null;
        },
        &[],
    );
    assert_waits_then_passes("unfinished workflow", busy, green());
}

#[test]
fn only_the_ci_workflow_of_the_default_branch_can_end_the_wait() {
    let failed_elsewhere = with_run(
        without_ci_run(green()),
        OTHER,
        |run| {
            run["path"] = json!(".github/workflows/other.yml");
            run["conclusion"] = json!("failure");
        },
        &[],
    );
    assert_waits_then_passes("unrelated workflow", failed_elsewhere, green());
    let other_branch = with_run(
        without_ci_run(green()),
        OTHER,
        |run| {
            run["head_branch"] = json!("release");
            run["conclusion"] = json!("cancelled");
        },
        &[],
    );
    assert_waits_then_passes("other branch", other_branch, green());
}

#[test]
fn a_publish_job_that_is_not_listed_yet_is_waited_for_although_ci_failed() {
    let unpublished = with_gate_run(green().green_run(|run| run["conclusion"] = json!("failure")));
    let published = with_run(
        Recorded(unpublished.0.clone()),
        OTHER,
        |run| run["path"] = json!(IMAGE),
        &[json!({"id": 2, "name": PUBLISH, "status": "completed", "conclusion": "success"})],
    );
    let run = drive(&unpublished, &published, 5, Some(PUBLISH));
    assert!(
        run.outcome.as_ref().is_ok_and(|outcome| outcome.ready),
        "{:?}",
        run.outcome
    );
    assert_eq!(run.pauses.len(), 5);
}

#[test]
fn a_commit_superseded_while_its_ended_ci_run_was_read_is_not_a_failure() {
    let ended = with_gate_run(cancelled());
    let behind = at_tip(Recorded::new(), AHEAD);
    let live = Live(RefCell::new(ended.0.clone()));
    let reads = Cell::new(0);
    let github = Moving {
        live: &live,
        later: &behind.0,
        reads: &reads,
    };
    let ignore = ["image-gate".to_owned()];
    let run = drive_on(
        &github,
        &request(&ignore, true, None),
        &|_| {},
        &Cell::new(Duration::ZERO),
    );
    assert!(
        run.outcome.as_ref().is_ok_and(|outcome| !outcome.ready),
        "{:?}",
        run.outcome
    );
    assert_eq!(run.pauses, Vec::<u64>::new());
}
