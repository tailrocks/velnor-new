// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use crate::budget::{jobs, run};
use crate::support::{fresh_dir, required_jobs};

const REPO: &str = "/repos/tailrocks/velnor-new";

fn failed_run() -> String {
    let failed = run("2026-11-01T00:00:10Z", "2026-11-01T00:06:50Z")
        .replace("\"conclusion\":\"success\"", "\"conclusion\":\"failure\"");
    assert!(failed.contains("\"conclusion\":\"failure\""), "{failed}");
    failed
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

fn serve_failed_run(attempt_jobs: String, verdict_jobs: &[(&str, &str)]) -> String {
    let mut responses = BTreeMap::new();
    responses.insert(
        REPO.to_owned(),
        serde_json::json!({"id": 1, "default_branch": "main"}).to_string(),
    );
    let empty = serde_json::json!({"total_count": 0, "workflow_runs": []}).to_string();
    let listed = serde_json::json!({
        "total_count": 1,
        "workflow_runs": [{
            "id": 9, "event": "pull_request", "run_attempt": 1, "head_branch": "feature",
            "status": "completed", "conclusion": "failure", "pull_requests": []
        }]
    })
    .to_string();
    for query in ["event=push&branch=main", "event=schedule"] {
        responses.insert(
            format!(
                "{REPO}/actions/workflows/ci.yml/runs?status=completed&{query}&per_page=100&page=1"
            ),
            empty.clone(),
        );
    }
    responses.insert(
        format!("{REPO}/actions/workflows/ci.yml/runs?status=completed&event=pull_request&per_page=100&page=1"),
        listed,
    );
    responses.insert(format!("{REPO}/actions/runs/9"), failed_run());
    responses.insert(
        format!("{REPO}/actions/runs/9/attempts/1/jobs?per_page=100&page=1"),
        attempt_jobs,
    );
    responses.insert(
        format!("{REPO}/actions/runs/9/jobs?filter=latest&per_page=100&page=1"),
        required_jobs(verdict_jobs),
    );
    crate::io::serve(responses)
}

fn measured_by_budget(verdict_jobs: &[(&str, &str)], required: Option<&str>) -> bool {
    let dir = fresh_dir("velnor-ci-required", "budget");
    std::fs::create_dir_all(dir.join(".velnor")).unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::write(
        dir.join(".velnor/rust-ci.toml"),
        "[budget]\npr_wall_seconds = 500\n",
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let measured_jobs = jobs(
        "2026-11-01T00:00:20Z",
        "2026-11-01T00:05:20Z",
        "2026-11-01T00:01:30Z",
    );
    let api = serve_failed_run(measured_jobs, verdict_jobs);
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

#[test]
fn the_collect_command_measures_a_failed_run_whose_required_check_passed() {
    let dir = fresh_dir("velnor-ci-required", "collect");
    let api = serve_failed_run(
        required_jobs(&[("rust-root", "skipped")]),
        &[("Gate", "success"), ("Required", "failure")],
    );
    let args = ["collect", "9", "--repo", "tailrocks/velnor-new"];

    let named = velnor_ci(&dir, &api, Some("Gate"), &args);
    let stderr = String::from_utf8_lossy(&named.stderr);
    assert!(named.status.success(), "{stderr}");

    let default = velnor_ci(&dir, &api, None, &args);
    let stderr = String::from_utf8_lossy(&default.stderr);
    assert!(!default.status.success(), "{stderr}");
    assert!(
        stderr.contains("run 9 concluded failure and its Required job did not succeed"),
        "{stderr}"
    );
}
