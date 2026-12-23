// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::verdict_carry_server::{Request, Response, Server, ok};

pub(crate) const HEAD: &str = "8ccf66903c461cebc87cc16ebff86a5b94c48c73";
pub(crate) const MERGE: &str = "2222222222222222222222222222222222222222";
pub(crate) const TOKEN: &str = "fixture-token";
pub(crate) const OWN: u64 = 20;
pub(crate) const BASE: &str = "3333333333333333333333333333333333333333";
pub(crate) const PULL: u64 = 7;
pub(crate) const REPOSITORY: &str = "owner/repo";
pub(crate) const CARRY: &str = velnor_model::CARRY_VERDICT_STEP;
pub(crate) const MORE_POLLS: [(&str, &str); 1] = [("VELNOR_CARRY_MAX_POLLS", "9")];
pub(crate) const RECORD: &str = "Record the verdict for pull request 7 into main";
pub(crate) const CARRIED: &str = "Record a carried verdict for pull request 7 into main";

pub(crate) fn runs_route() -> String {
    "/repos/owner/repo/actions/workflows/ci.yml/runs".to_owned()
}

pub(crate) fn jobs_route(run: u64) -> String {
    format!("/repos/owner/repo/actions/runs/{run}/jobs")
}

pub(crate) fn started_at(minute: u64) -> String {
    format!("2026-12-05T10:{:02}:{:02}Z", minute / 60, minute % 60)
}

pub(crate) fn run(id: u64, status: &str) -> Value {
    json!({
        "id": id,
        "status": status,
        "conclusion": (status == "completed").then_some("success"),
        "event": "pull_request",
        "head_sha": HEAD,
        "run_attempt": 1,
        "run_started_at": started_at(id),
        "html_url": format!("https://github.com/owner/repo/actions/runs/{id}"),
        "pull_requests": [linked(PULL, BASE)],
        "head_repository": {"full_name": REPOSITORY},
    })
}

pub(crate) fn linked(number: u64, base: &str) -> Value {
    json!({"number": number, "base": {"ref": "main", "sha": base, "repo": {
        "id": 1, "name": "repo", "url": format!("https://api.github.com/repos/{REPOSITORY}")}}})
}

pub(crate) fn event_value(number: u64, head_repository: &str, base: &str) -> Value {
    json!({
        "action": "labeled",
        "pull_request": {
            "number": number,
            "head": {"sha": HEAD, "repo": {"full_name": head_repository}},
            "base": {"ref": "main", "sha": base, "repo": {"full_name": REPOSITORY}},
        },
    })
}

pub(crate) fn event(number: u64, head_repository: &str, base: &str) -> String {
    event_value(number, head_repository, base).to_string()
}

fn event_file(payload: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "velnor-carry-event-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, payload).unwrap_or_else(|e| unreachable!("{e}"));
    path
}

pub(crate) fn with(mut value: Value, key: &str, new: Value) -> Value {
    value[key] = new;
    value
}

pub(crate) fn runs_of(total: usize, runs: &[Value]) -> String {
    json!({"total_count": total, "workflow_runs": runs}).to_string()
}

pub(crate) fn runs(runs: &[Value]) -> String {
    runs_of(runs.len(), runs)
}

pub(crate) fn job(name: &str, conclusion: Option<&str>, steps: &[(&str, Option<&str>)]) -> Value {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(step, outcome)| json!({"name": step, "conclusion": outcome}))
        .collect();
    json!({
        "id": 9,
        "name": name,
        "conclusion": conclusion,
        "run_attempt": 1,
        "created_at": "2026-12-05T10:00:00Z",
        "steps": steps,
    })
}

pub(crate) fn jobs_of(total: usize, jobs: &[Value]) -> String {
    let jobs: Vec<Value> = jobs
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, mut job)| {
            job["id"] = json!(index + 1);
            job
        })
        .collect();
    json!({"total_count": total, "jobs": jobs}).to_string()
}

pub(crate) fn jobs(jobs: &[Value]) -> String {
    jobs_of(jobs.len(), jobs)
}

pub(crate) fn required(record: &str, conclusion: Option<&str>, carry: Option<&str>) -> Value {
    job(
        "Required",
        conclusion,
        &[(record, Some("success")), (CARRY, carry)],
    )
}

pub(crate) fn real_of(record: &str, conclusion: Option<&str>) -> String {
    jobs(&[
        job("rust-plan", Some("success"), &[]),
        required(record, conclusion, Some("skipped")),
    ])
}

pub(crate) fn real(conclusion: Option<&str>) -> String {
    real_of(RECORD, conclusion)
}

pub(crate) fn real_running(with_required: bool) -> String {
    if with_required {
        jobs(&[
            job("rust-plan", Some("success"), &[]),
            required(RECORD, None, None),
        ])
    } else {
        jobs(&[job("rust-plan", None, &[])])
    }
}

pub(crate) fn carry(conclusion: Option<&str>, step: Option<&str>) -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("rust-lint", Some("skipped"), &[]),
        required(CARRIED, conclusion, step),
    ])
}

pub(crate) struct Carried {
    pub(crate) code: Option<i32>,
    pub(crate) output: String,
    pub(crate) requests: Vec<Request>,
    pub(crate) took: Duration,
}

const KILLED_AFTER: Duration = Duration::from_secs(60);

impl Carried {
    pub(crate) fn failed(&self) -> bool {
        self.code.is_some_and(|code| code != 0)
    }

    pub(crate) fn calls(&self, route: &str) -> usize {
        self.requests
            .iter()
            .filter(|request| request.target.split('?').next() == Some(route))
            .count()
    }
}

pub(crate) fn carry_with(
    routes: Vec<(String, Vec<Response>)>,
    settings: &[(&str, &str)],
) -> Carried {
    carry_for(routes, &event(PULL, REPOSITORY, BASE), settings)
}

pub(crate) fn carry_for(
    routes: Vec<(String, Vec<Response>)>,
    payload: &str,
    settings: &[(&str, &str)],
) -> Carried {
    let event = event_file(payload);
    let server = Server::start(routes).unwrap_or_else(|e| unreachable!("{e}"));
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["verdict", "carry"])
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("GITHUB_API_URL", format!("http://{}", server.address()))
        .env("GITHUB_TOKEN", TOKEN)
        .env("GITHUB_REPOSITORY", "owner/repo")
        .env(
            "GITHUB_WORKFLOW_REF",
            "owner/repo/.github/workflows/ci.yml@refs/pull/7/merge",
        )
        .env("GITHUB_RUN_ID", OWN.to_string())
        .env("GITHUB_EVENT_PATH", &event)
        .env("GITHUB_SHA", MERGE)
        .env("VELNOR_HEAD_SHA", HEAD)
        .env("VELNOR_REQUIRED_CHECK", "Required")
        .env("VELNOR_CARRY_POLL_SECONDS", "0")
        .env("VELNOR_CARRY_MAX_POLLS", "3")
        .envs(settings.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    while matches!(child.try_wait(), Ok(None)) && started.elapsed() < KILLED_AFTER {
        thread::sleep(Duration::from_millis(5));
    }
    let took = started.elapsed();
    child.kill().ok();
    let output = child
        .wait_with_output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::remove_file(&event).ok();
    Carried {
        code: output.status.code(),
        output: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        requests: server.requests(),
        took,
    }
}

pub(crate) fn scene_with(
    listings: Vec<String>,
    jobs: Vec<(u64, Vec<String>)>,
    settings: &[(&str, &str)],
) -> Carried {
    let mut routes = vec![(runs_route(), listings.into_iter().map(ok).collect())];
    routes.extend(
        jobs.into_iter()
            .map(|(id, bodies)| (jobs_route(id), bodies.into_iter().map(ok).collect())),
    );
    carry_with(routes, settings)
}

pub(crate) fn scene(listings: Vec<String>, jobs: Vec<(u64, Vec<String>)>) -> Carried {
    scene_with(listings, jobs, &[])
}

pub(crate) fn one(id: u64, body: String) -> (u64, Vec<String>) {
    (id, vec![body])
}
