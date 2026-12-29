// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::{Cell, RefCell};
use std::time::Duration;

use serde_json::{Value, json};
use velnor_ci::error::CiError;
use velnor_ci::github::{GitHub, repo_path, run_jobs_path, run_path, runs_path};
use velnor_ci::image_deploy::gate::Clock;
use velnor_ci::image_deploy::wake::wake;
use velnor_ci::release_family::GitHubPost;

use crate::support::repo;

const SHA: &str = "0123456789012345678901234567890123456789";
const RUN: u64 = 500;
const REPOSITORY: u64 = 7;

struct Fake {
    runs: Value,
    states: Vec<(Value, Vec<Value>)>,
    at: Cell<usize>,
    posted: RefCell<Vec<String>>,
}

impl GitHub for Fake {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let (run, jobs) = &self.states[self.at.get().min(self.states.len() - 1)];
        let body = if path == repo_path(&repo()) {
            json!({"id": REPOSITORY, "default_branch": "main"})
        } else if path == runs_path(&repo(), SHA, 1) {
            self.runs.clone()
        } else if path == run_path(&repo(), RUN) {
            run.clone()
        } else if path == run_jobs_path(&repo(), RUN, 1) {
            json!({"total_count": jobs.len(), "jobs": jobs})
        } else {
            return Err(CiError::new(format!("unexpected GET {path}")));
        };
        Ok(body.to_string())
    }
}

impl GitHubPost for Fake {
    fn post(&self, path: &str, _: &str) -> Result<String, CiError> {
        self.posted.borrow_mut().push(path.to_owned());
        Ok("{}".to_owned())
    }
}

fn run(status: &str) -> Value {
    json!({
        "id": RUN, "event": "push", "status": status, "head_branch": "main",
        "head_sha": SHA, "head_repository": {"id": REPOSITORY},
        "path": ".github/workflows/image.yml"
    })
}

fn job(id: u64, name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({"id": id, "name": name, "status": status, "conclusion": conclusion})
}

fn build() -> Value {
    job(1, "image-svc-build", "completed", Some("success"))
}

fn gate(status: &str, conclusion: Option<&str>) -> Value {
    job(2, "image-gate", status, conclusion)
}

fn listed(runs: &[Value]) -> Value {
    json!({"total_count": runs.len(), "workflow_runs": runs})
}

struct Woken {
    report: Result<String, String>,
    posted: Vec<String>,
    waited: Duration,
}

fn woken_from(runs: Value, states: Vec<(Value, Vec<Value>)>) -> Woken {
    let fake = Fake {
        runs,
        states,
        at: Cell::new(0),
        posted: RefCell::new(Vec::new()),
    };
    let elapsed = Cell::new(Duration::ZERO);
    let clock = Clock {
        now: &|| elapsed.get(),
        sleep: &|pause| {
            elapsed.set(elapsed.get() + pause);
            fake.at.set(fake.at.get() + 1);
        },
    };
    let report = wake(&fake, &repo(), SHA, &clock).map_err(|error| error.to_string());
    Woken {
        report,
        posted: fake.posted.take(),
        waited: elapsed.get(),
    }
}

fn woken(states: Vec<(Value, Vec<Value>)>) -> Woken {
    let first = states[0].0.clone();
    woken_from(listed(&[first]), states)
}

fn restart() -> String {
    format!("{}/rerun-failed-jobs", run_path(&repo(), RUN))
}

fn failed_gate() -> (Value, Vec<Value>) {
    (
        run("completed"),
        vec![build(), gate("completed", Some("failure"))],
    )
}

#[test]
fn a_gate_that_asked_too_early_is_restarted_once() {
    let done = woken(vec![failed_gate()]);
    assert_eq!(done.posted, [restart()]);
    assert_eq!(done.waited, Duration::ZERO);
}

#[test]
fn a_gate_that_has_not_asked_yet_is_left_to_ask() {
    for jobs in [
        vec![job(1, "image-svc-build", "in_progress", None)],
        vec![build(), gate("queued", None)],
    ] {
        let done = woken(vec![(run("in_progress"), jobs)]);
        assert_eq!(done.posted, Vec::<String>::new());
        assert_eq!(done.waited, Duration::ZERO);
    }
}

#[test]
fn ci_that_ends_while_the_gate_is_asking_still_restarts_it() {
    for first in [
        gate("in_progress", None),
        gate("completed", Some("failure")),
    ] {
        let done = woken(vec![
            (run("in_progress"), vec![build(), first]),
            failed_gate(),
        ]);
        assert_eq!(done.posted, [restart()]);
    }
}

#[test]
fn a_gate_that_succeeds_late_is_not_restarted() {
    let done = woken(vec![
        (run("in_progress"), vec![build(), gate("in_progress", None)]),
        (
            run("completed"),
            vec![build(), gate("completed", Some("success"))],
        ),
    ]);
    assert_eq!(done.posted, Vec::<String>::new());
}

#[test]
fn a_second_wake_after_a_published_attempt_restarts_nothing() {
    let done = woken(vec![(
        run("completed"),
        vec![
            build(),
            gate("completed", Some("success")),
            job(3, "image-svc-publish", "completed", Some("failure")),
        ],
    )]);
    assert_eq!(done.posted, Vec::<String>::new());
    assert!(done.report.is_ok());
}

#[test]
fn another_failed_job_keeps_the_run_as_it_is() {
    let done = woken(vec![(
        run("completed"),
        vec![
            job(1, "image-svc-build", "completed", Some("failure")),
            gate("completed", Some("failure")),
        ],
    )]);
    assert_eq!(done.posted, Vec::<String>::new());
    assert!(
        done.report
            .as_ref()
            .is_err_and(|error| error.contains("image-svc-build"))
    );
}

#[test]
fn only_the_push_run_of_this_commit_on_the_default_branch_of_this_repository_counts() {
    let changed = |key: &str, value: Value| {
        let mut other = run("completed");
        other[key] = value;
        other
    };
    for other in [
        changed("event", json!("pull_request")),
        changed("head_branch", json!("svc-v1.0.0")),
        changed("head_repository", json!({"id": REPOSITORY + 1})),
        changed("head_sha", json!("f".repeat(40))),
        changed("path", json!(".github/workflows/ci.yml")),
    ] {
        let done = woken_from(listed(&[other]), vec![failed_gate()]);
        assert_eq!(done.posted, Vec::<String>::new());
        assert!(done.report.is_ok());
    }
    assert_eq!(
        woken_from(listed(&[]), vec![failed_gate()]).posted,
        Vec::<String>::new()
    );
}

#[test]
fn a_run_that_never_ends_fails_the_waker_after_a_bounded_wait() {
    let done = woken(vec![(
        run("in_progress"),
        vec![build(), gate("completed", Some("failure"))],
    )]);
    assert_eq!(done.posted, Vec::<String>::new());
    assert!(done.report.is_err());
    assert_eq!(done.waited, Duration::from_mins(5));
}

#[test]
fn a_gate_that_is_still_waiting_for_other_checks_is_left_to_finish() {
    let done = woken(vec![(
        run("in_progress"),
        vec![build(), gate("in_progress", None)],
    )]);
    assert_eq!(done.posted, Vec::<String>::new());
    assert!(done.report.is_ok());
    assert_eq!(done.waited, Duration::from_mins(5));
}
