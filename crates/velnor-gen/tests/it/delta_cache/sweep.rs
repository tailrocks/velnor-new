// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::yaml_tree::document;
use serde_json::{Value, json};
use velnor_gen::expected_files;

const CLOSED_JOB: &str = "rust-trim-closed";
const MAINTENANCE_JOB: &str = "rust-trim";
const SWEEP: &str = "--sweep";
const NOT_CLOSED: &str = "github.event.pull_request.state != 'closed'";

fn render(version: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(document(&workflow(&pinned(version, "")?)?)?)
}

fn trims(job: &Value) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["run"].as_str())
        .filter(|run| run.contains("cache trim-deltas"))
        .map(|run| {
            run.rsplit_once("trim-deltas ")
                .map_or(run, |(_, args)| args)
                .to_owned()
        })
        .collect()
}

#[test]
fn a_helper_with_the_delta_sweep_renders_no_cleanup_workflow_and_a_helper_before_it_keeps_it()
-> TestResult {
    let before = expected_files(&pinned("0.1.130", "")?)?;
    assert!(before.contains_key(&velnor_render::DELTA_CLEANUP_PATH));
    let swept = expected_files(&pinned("0.1.131", "")?)?;
    assert!(!swept.contains_key(&velnor_render::DELTA_CLEANUP_PATH));
    assert!(swept.contains_key(&velnor_model::RepoPath::new(".github/workflows/ci.yml")?));
    Ok(())
}

#[test]
fn a_helper_with_the_delta_sweep_gets_one_closed_job_with_minimal_permissions_and_no_checkout()
-> TestResult {
    let ci = render("0.1.131")?;
    assert!(
        ci["on"]["pull_request"]["types"]
            .as_array()
            .is_some_and(|types| types.contains(&json!("closed"))),
        "{ci}"
    );
    let closed = &ci["jobs"][CLOSED_JOB];
    assert_eq!(
        closed["permissions"],
        json!({"actions": "write", "pull-requests": "read"})
    );
    let condition = closed["if"].as_str().ok_or("no condition")?;
    assert!(
        condition.contains("github.event.action == 'closed'"),
        "{condition}"
    );
    assert!(!condition.contains("!="), "{condition}");
    assert_eq!(closed["timeout-minutes"], 5);
    assert!(closed.get("needs").is_none(), "{closed}");
    assert_eq!(trims(closed), ["--pr \"$PULL_REQUEST\""]);
    assert!(!closed.to_string().contains("checkout"), "{closed}");
    Ok(())
}

#[test]
fn every_other_job_of_a_helper_with_the_delta_sweep_skips_a_closed_pull_request() -> TestResult {
    let ci = render("0.1.131")?;
    let jobs = ci["jobs"].as_object().ok_or("no jobs")?;
    assert!(jobs.len() > 2, "{ci}");
    for (id, job) in jobs.iter().filter(|(id, _)| id.as_str() != CLOSED_JOB) {
        let condition = job["if"].as_str().unwrap_or_default();
        assert!(condition.contains(NOT_CLOSED), "{id}: {condition}");
    }
    Ok(())
}

fn budget_condition(job: &Value) -> Option<&str> {
    job["steps"]
        .as_array()?
        .iter()
        .find(|step| step["name"] == "Enforce the repository cache budget")?["if"]
        .as_str()
}

#[test]
fn the_cache_budget_runs_after_a_failed_sweep_only_where_there_is_a_sweep() -> TestResult {
    let swept = render("0.1.131")?;
    let condition = budget_condition(&swept["jobs"][MAINTENANCE_JOB]).ok_or("no condition")?;
    assert!(condition.contains("always()"), "{condition}");
    let before = render("0.1.130")?;
    assert_eq!(budget_condition(&before["jobs"][MAINTENANCE_JOB]), None);
    Ok(())
}

#[test]
fn cache_maintenance_sweeps_the_delta_caches_only_for_a_helper_with_the_delta_sweep() -> TestResult
{
    let swept = render("0.1.131")?;
    let maintenance = &swept["jobs"][MAINTENANCE_JOB];
    assert_eq!(maintenance["name"], "Cache maintenance");
    assert_eq!(trims(maintenance), [SWEEP]);
    assert_eq!(trims(&swept["jobs"][CLOSED_JOB]).len(), 1);
    let before = render("0.1.130")?;
    assert_eq!(before["jobs"][MAINTENANCE_JOB]["name"], "Cache maintenance");
    assert!(!before.to_string().contains("trim-deltas"), "{before}");
    assert!(before["jobs"].get(CLOSED_JOB).is_none(), "{before}");
    assert!(
        !before["on"]["pull_request"]["types"]
            .as_array()
            .is_some_and(|types| types.contains(&json!("closed"))),
        "{before}"
    );
    Ok(())
}
