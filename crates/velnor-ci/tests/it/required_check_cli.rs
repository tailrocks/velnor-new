// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, PoisonError};

use crate::budget::{jobs, run};
use crate::io::serve_recording;
use crate::support::{fresh_dir, required_jobs};

const REPO: &str = "/repos/tailrocks/velnor-new";

type Log = Arc<Mutex<Vec<String>>>;

fn run_concluded(conclusion: &str) -> String {
    let concluded = run("2026-11-01T00:00:10Z", "2026-11-01T00:06:50Z").replace(
        "\"conclusion\":\"success\"",
        &format!("\"conclusion\":\"{conclusion}\""),
    );
    assert!(
        concluded.contains(&format!("\"conclusion\":\"{conclusion}\"")),
        "{concluded}"
    );
    concluded
}

fn velnor_ci(dir: &Path, api: &str, required: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .arg("bench")
        .args(args)
        .current_dir(dir)
        .env("GITHUB_API_URL", api)
        .env("GITHUB_TOKEN", "recorded")
        .env_remove("VELNOR_REQUIRED_CHECK")
        .env_remove("GITHUB_RUN_ID")
        .env_remove("GITHUB_STEP_SUMMARY");
    if let Some(name) = required {
        command.env("VELNOR_REQUIRED_CHECK", name);
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

fn serve_run(conclusion: &str, attempt_jobs: String, verdict_pages: Vec<String>) -> (String, Log) {
    let mut responses = BTreeMap::new();
    responses.insert(
        REPO.to_owned(),
        (
            200,
            serde_json::json!({"id": 1, "default_branch": "main"}).to_string(),
        ),
    );
    let empty = serde_json::json!({"total_count": 0, "workflow_runs": []}).to_string();
    let listed = serde_json::json!({
        "total_count": 1,
        "workflow_runs": [{
            "id": 9, "event": "pull_request", "run_attempt": 1, "head_branch": "feature",
            "status": "completed", "conclusion": conclusion, "pull_requests": []
        }]
    })
    .to_string();
    for query in ["event=push&branch=main", "event=schedule"] {
        responses.insert(
            format!(
                "{REPO}/actions/workflows/ci.yml/runs?status=completed&{query}&per_page=100&page=1"
            ),
            (200, empty.clone()),
        );
    }
    responses.insert(
        format!("{REPO}/actions/workflows/ci.yml/runs?status=completed&event=pull_request&per_page=100&page=1"),
        (200, listed),
    );
    responses.insert(
        format!("{REPO}/actions/runs/9"),
        (200, run_concluded(conclusion)),
    );
    responses.insert(
        format!("{REPO}/actions/runs/9/attempts/1/jobs?per_page=100&page=1"),
        (200, attempt_jobs),
    );
    for (index, body) in verdict_pages.into_iter().enumerate() {
        responses.insert(
            format!(
                "{REPO}/actions/runs/9/jobs?filter=latest&per_page=100&page={}",
                index + 1
            ),
            (200, body),
        );
    }
    serve_recording(responses)
}

fn measured_jobs() -> String {
    jobs(
        "2026-11-01T00:00:20Z",
        "2026-11-01T00:05:20Z",
        "2026-11-01T00:01:30Z",
    )
}

fn measured_by_budget(verdict_jobs: &[(&str, &str)], required: Option<&str>) -> bool {
    let dir = fresh_dir("velnor-ci-required", "budget");
    std::fs::create_dir_all(dir.join(".velnor")).unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::write(
        dir.join(".velnor/rust-ci.toml"),
        "[budget]\npr_wall_seconds = 500\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let (api, _log) = serve_run(
        "failure",
        measured_jobs(),
        vec![required_jobs(verdict_jobs)],
    );
    let output = velnor_ci(
        &dir,
        &api,
        required,
        &["budget", "--repo", "tailrocks/velnor-new"],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let measured = stdout.contains("pull request: 1 runs");
    assert!(
        measured || stderr.contains("no successful run"),
        "{stdout}{stderr}"
    );
    measured
}

#[test]
fn the_budget_command_measures_a_failed_run_whose_required_check_passed() {
    let both = [("Gate", "success"), ("Required", "failure")];
    assert!(measured_by_budget(&both, Some("Gate")));
    assert!(!measured_by_budget(&both, None));
    assert!(measured_by_budget(&[("Required", "success")], Some("")));
}

fn collect_exit(
    conclusion: &str,
    verdict_jobs: &[(&str, &str)],
    required: Option<&str>,
) -> (Output, Log) {
    let dir = fresh_dir("velnor-ci-required", "collect");
    let (api, log) = serve_run(
        conclusion,
        required_jobs(&[("rust-root", "skipped")]),
        vec![required_jobs(verdict_jobs)],
    );
    let args = ["collect", "9", "--repo", "tailrocks/velnor-new"];
    (velnor_ci(&dir, &api, required, &args), log)
}

#[test]
fn the_collect_command_measures_a_failed_run_whose_required_check_passed() {
    let jobs = [("Gate", "success"), ("Required", "failure")];
    let (named, _) = collect_exit("failure", &jobs, Some("Gate"));
    let stderr = String::from_utf8_lossy(&named.stderr);
    assert!(named.status.success(), "{stderr}");

    let (default, _) = collect_exit("failure", &jobs, None);
    let stderr = String::from_utf8_lossy(&default.stderr);
    assert!(!default.status.success(), "{stderr}");
    assert!(
        stderr.contains("run 9 concluded failure and its Required job did not succeed"),
        "{stderr}"
    );
}

#[test]
fn the_collect_command_refuses_a_success_run_whose_only_required_job_is_another_name() {
    let (output, _) = collect_exit("success", &[("Required (ignored event)", "success")], None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("its Required job did not succeed"),
        "{stderr}"
    );
}

#[test]
fn the_collect_command_refuses_a_cancelled_run_without_asking_for_its_jobs() {
    let (output, log) = collect_exit("cancelled", &[("Required", "success")], None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("cancelled"), "{stderr}");
    let seen = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(seen.iter().all(|path| !path.contains("/jobs")), "{seen:?}");
}

fn five_hundred_jobs(required_on_first_page: &str) -> Vec<String> {
    (0..5)
        .map(|page| {
            let names: Vec<String> = (0..100).map(|n| format!("filler-{page}-{n}")).collect();
            let mut entries: Vec<(&str, &str)> =
                names.iter().map(|n| (n.as_str(), "success")).collect();
            if page == 0 {
                entries[0] = ("Required", required_on_first_page);
            }
            crate::support::required_jobs_from(page * 100 + 1, &entries, 500)
        })
        .chain(std::iter::once(crate::support::required_jobs_from(
            501,
            &[],
            500,
        )))
        .collect()
}

#[test]
fn the_collect_command_accepts_a_run_with_exactly_five_hundred_jobs() {
    let dir = fresh_dir("velnor-ci-required", "five-hundred");
    let (api, log) = serve_run(
        "success",
        required_jobs(&[("rust-root", "skipped")]),
        five_hundred_jobs("success"),
    );
    let args = ["collect", "9", "--repo", "tailrocks/velnor-new"];
    let output = velnor_ci(&dir, &api, None, &args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let seen = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let pages = seen
        .iter()
        .filter(|path| path.contains("jobs?filter=latest"))
        .count();
    assert_eq!(pages, 6, "{seen:?}");
}

#[test]
fn the_budget_command_says_when_its_history_stopped_at_the_lookup_cap() {
    let mut responses = BTreeMap::new();
    responses.insert(
        REPO.to_owned(),
        (
            200,
            serde_json::json!({"id": 1, "default_branch": "main"}).to_string(),
        ),
    );
    let empty = serde_json::json!({"total_count": 0, "workflow_runs": []}).to_string();
    for query in ["event=push&branch=main", "event=schedule"] {
        responses.insert(
            format!(
                "{REPO}/actions/workflows/ci.yml/runs?status=completed&{query}&per_page=100&page=1"
            ),
            (200, empty.clone()),
        );
    }
    let listed: Vec<_> = (1000..1100)
        .map(|id| {
            responses.insert(
                format!("{REPO}/actions/runs/{id}/jobs?filter=latest&per_page=100&page=1"),
                (200, required_jobs(&[("Required", "failure")])),
            );
            serde_json::json!({
                "id": id, "event": "pull_request", "run_attempt": 1, "head_branch": "feature",
                "status": "completed", "conclusion": "failure", "pull_requests": []
            })
        })
        .collect();
    responses.insert(
        format!("{REPO}/actions/workflows/ci.yml/runs?status=completed&event=pull_request&per_page=100&page=1"),
        (
            200,
            serde_json::json!({"total_count": 1000, "workflow_runs": listed}).to_string(),
        ),
    );
    responses.insert(
        format!("{REPO}/actions/workflows/ci.yml/runs?status=completed&event=pull_request&per_page=100&page=2"),
        (
            200,
            serde_json::json!({"total_count": 1000, "workflow_runs": [{
                "id": 9999, "event": "pull_request", "run_attempt": 1, "head_branch": "feature",
                "status": "completed", "conclusion": "success", "pull_requests": []
            }]})
            .to_string(),
        ),
    );
    let (api, log) = serve_recording(responses);
    let dir = fresh_dir("velnor-ci-required", "cap");
    std::fs::create_dir_all(dir.join(".velnor")).unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::write(
        dir.join(".velnor/rust-ci.toml"),
        "[budget]\npr_wall_seconds = 500\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let output = velnor_ci(
        &dir,
        &api,
        None,
        &["budget", "--repo", "tailrocks/velnor-new"],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("the pull request history stopped at the lookup cap after 100 lookups before any passed run"),
        "{stdout}"
    );
    let seen = log.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        seen.iter().all(|path| !path.contains("runs/9999")),
        "{seen:?}"
    );
    let lookups = seen
        .iter()
        .filter(|path| path.contains("jobs?filter=latest"))
        .count();
    assert_eq!(lookups, 100);
}
