// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::generated_check_source::{FROM_SOURCE, rendered as generated};
use crate::pipeline::workflow;

const HEAD_SHA: &str = "${{ github.event.pull_request.head.sha || github.sha }}";
const TOKEN: &str = "${{ (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) && github.token || '' }}";

fn rendered(version: &str, blocks: bool) -> Result<Value, Box<dyn std::error::Error>> {
    rendered_with(version, &format!("cache_check_blocks = {blocks}\n"))
}

fn rendered_with(version: &str, config: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let view = crate::base_save::pinned(version, config)?;
    Ok(serde_saphyr::from_str(&crate::archive::plain_invocations(
        &workflow(&view)?,
    ))?)
}

fn check_step<'a>(workflow: &'a Value, job: &str) -> Result<&'a Value, Box<dyn std::error::Error>> {
    workflow["jobs"][job]["steps"]
        .as_array()
        .ok_or("steps")?
        .iter()
        .find(|step| step["name"] == "Check cache waste")
        .ok_or_else(|| format!("{job} has no Check cache waste step").into())
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

#[test]
fn both_publishing_jobs_run_the_check_run_step_on_the_head_commit_with_a_token_that_forks_do_not_get()
-> TestResult {
    let parsed = rendered("0.1.129", false)?;
    for job in ["required", "rust-trim"] {
        let step = check_step(&parsed, job)?;
        assert_eq!(
            step["run"],
            "velnor-ci report --check \"$RUNNER_TEMP/ci-metrics\" --check-run Cache",
            "{job}"
        );
        assert_eq!(step["continue-on-error"], true, "{job}");
        assert_eq!(step["env"]["VELNOR_REPORT_HEAD_SHA"], HEAD_SHA, "{job}");
        assert_eq!(step["env"]["GITHUB_TOKEN"], TOKEN, "{job}");
        assert_eq!(step["env"]["VELNOR_REPORT_PRODUCERS"], "rust", "{job}");
    }
    Ok(())
}

#[test]
fn required_publishes_off_push_and_cache_maintenance_waits_for_every_producer() -> TestResult {
    let parsed = rendered_with("0.1.129", "shape = \"lint-test\"\n")?;
    assert!(parsed["jobs"].get("cache").is_none());
    assert!(
        parsed["jobs"]
            .as_object()
            .ok_or("jobs")?
            .values()
            .all(|job| job["name"] != "Cache")
    );
    let required = &parsed["jobs"]["required"];
    assert!(!strings(&required["needs"]).contains(&"cache"));
    assert_eq!(
        required["permissions"],
        serde_json::json!({"actions": "read", "checks": "write", "contents": "read"})
    );
    for name in ["Download cache metrics", "Check cache waste"] {
        let step = required["steps"]
            .as_array()
            .ok_or("steps")?
            .iter()
            .find(|step| step["name"] == name)
            .ok_or(name)?;
        assert_eq!(
            step["if"], "${{ always() && github.event_name != 'push' }}",
            "{name}"
        );
    }
    let maintenance = &parsed["jobs"]["rust-trim"];
    assert_eq!(maintenance["permissions"]["checks"], "write");
    let producers = serde_json::json!(["rust-lint", "rust-test"]);
    assert_eq!(maintenance["needs"], producers);
    assert_eq!(
        check_step(&parsed, "rust-trim")?["if"],
        "${{ !cancelled() }}"
    );
    Ok(())
}

#[test]
fn no_job_that_holds_checks_write_runs_repository_code() -> TestResult {
    let parsed = rendered("0.1.129", false)?;
    let writers: Vec<(&String, &Value)> = parsed["jobs"]
        .as_object()
        .ok_or("jobs")?
        .iter()
        .filter(|(_, job)| job["permissions"]["checks"] == "write")
        .collect();
    let names: Vec<&str> = writers.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["required", "rust-trim"]);
    for (name, job) in writers {
        for step in job["steps"].as_array().ok_or("steps")? {
            let run = step["run"].as_str().unwrap_or_default();
            let uses = step["uses"].as_str().unwrap_or_default();
            assert!(!run.contains("cargo"), "{name}: {run}");
            assert!(!run.contains("$VELNOR_EXEC\" run "), "{name}: {run}");
            assert!(
                !uses.starts_with("./") && !uses.starts_with("actions/checkout"),
                "{name}: {uses}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_cache_job_stays_below_the_gate_and_when_the_check_blocks() -> TestResult {
    for (version, blocks, job) in [
        ("0.1.128", false, true),
        ("0.1.129", true, true),
        ("0.1.129", false, false),
    ] {
        let parsed = rendered(version, blocks)?;
        assert_eq!(parsed["jobs"].get("cache").is_some(), job, "{version} {blocks}");
        assert_eq!(
            strings(&parsed["jobs"]["required"]["needs"]).contains(&"cache"),
            job && blocks,
            "{version} {blocks}"
        );
        assert_eq!(
            parsed["jobs"]
                .as_object()
                .ok_or("jobs")?
                .values()
                .any(|job| job["permissions"]["checks"].is_string()),
            !job,
            "{version} {blocks}"
        );
    }
    Ok(())
}

#[test]
fn cache_maintenance_also_waits_for_a_producer_that_saves_nothing() -> TestResult {
    let config = format!("{}\n{}", crate::lint_lane::LINT, FROM_SOURCE);
    let parsed = crate::yaml_tree::document(&generated(&config, "0.1.129")?)?;
    let producer = "lint-generated-check";
    assert!(strings(&parsed["jobs"]["rust-trim"]["needs"]).contains(&producer));
    let produced = check_step(&parsed, "rust-trim")?["env"]["VELNOR_REPORT_PRODUCERS"]
        .as_str()
        .ok_or("producers")?
        .to_owned();
    assert!(produced.split(',').any(|lane| lane == producer), "{produced}");
    Ok(())
}
