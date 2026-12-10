// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::lint_lane::{IDS, LINT, MISE};
use crate::pipeline::{view, workflow};

const SKIP: &str = "needs.rust-plan.outputs.skip_push != 'true'";
const MERGE_GROUP_SKIP: &str = "steps.merge_group.outputs.skip != 'true'";

fn repo(roots: &[&str], knob: bool) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!(
        "{}{LINT}",
        if knob {
            "[ci]\nskip_push_after_merge_group = true\n\n"
        } else {
            ""
        }
    );
    let mut repo = view(roots, Some(config.as_bytes()))?;
    repo.files
        .insert(RepoPath::new("mise.toml")?, MISE.as_bytes().to_vec());
    crate::pipeline::pin_helper(&mut repo, "0.1.103")?;
    Ok(repo)
}

fn jobs(roots: &[&str], knob: bool) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&workflow(&repo(roots, knob)?)?)?["jobs"].clone())
}

#[test]
fn planned_lint_jobs_wait_for_the_plan_and_skip_every_step_after_a_queue_run() -> TestResult {
    let all = jobs(&["Cargo.toml", "lab/Cargo.toml"], true)?;
    for id in IDS {
        let job = &all[id];
        assert_eq!(job["needs"], serde_json::json!(["rust-plan"]), "{id}");
        let steps = job["steps"].as_array().ok_or("steps")?;
        assert!(steps.len() >= 3, "{id}");
        for step in steps {
            let when = step["if"].as_str().unwrap_or_default();
            assert!(when.contains(SKIP), "{id} {step}");
        }
    }
    assert!(
        all["required"]["needs"]
            .as_array()
            .ok_or("needs")?
            .iter()
            .all(|need| all.get(need.as_str().unwrap_or_default()).is_some())
    );
    Ok(())
}

fn folded(all: &Value) -> Result<Vec<&Value>, Box<dyn std::error::Error>> {
    Ok(all["rust"]["steps"]
        .as_array()
        .ok_or("steps")?
        .iter()
        .filter(|step| {
            step["run"].as_str().is_some_and(|run| {
                ["jactionlint", "alint", "bash scripts/alint", "mise run"]
                    .iter()
                    .any(|tool| run.starts_with(tool))
            }) || step["with"]["install_args"].is_string()
        })
        .collect())
}

#[test]
fn a_single_job_workflow_folds_its_lints_into_the_rust_job_and_skips_them_after_a_queue_run()
-> TestResult {
    let all = jobs(&["Cargo.toml"], true)?;
    for id in IDS {
        assert!(all[id].is_null(), "{id}");
    }
    let steps = all["rust"]["steps"].as_array().ok_or("steps")?;
    let ask = steps
        .iter()
        .position(|step| step["name"] == "velnor-ci merge-group-passed")
        .ok_or("no merge-group-passed step")?;
    let folded = folded(&all)?;
    assert_eq!(folded.len(), 7, "{folded:?}");
    let first = steps
        .iter()
        .position(|step| step == folded[0])
        .ok_or("first folded step")?;
    assert!(ask < first, "ask at {ask}, first folded step at {first}");
    for step in folded {
        let when = step["if"].as_str().unwrap_or_default();
        assert!(when.contains(MERGE_GROUP_SKIP), "{step}");
    }
    Ok(())
}

#[test]
fn lint_jobs_are_untouched_without_the_knob() -> TestResult {
    let all = jobs(&["Cargo.toml", "lab/Cargo.toml"], false)?;
    for id in IDS {
        let job = &all[id];
        assert!(!job.to_string().contains("skip_push"), "{id}: {job}");
        assert!(job["needs"].is_null(), "{id}: {job}");
    }
    let single = jobs(&["Cargo.toml"], false)?;
    for step in folded(&single)? {
        let when = step["if"].as_str().unwrap_or_default();
        assert!(!when.contains(MERGE_GROUP_SKIP), "{step}");
    }
    Ok(())
}
