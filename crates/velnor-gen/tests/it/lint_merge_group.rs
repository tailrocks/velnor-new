// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::lint_lane::{IDS, LINT, LINT_OWN, MISE};
use crate::pipeline::{view, workflow};

const SKIP: &str = "needs.rust-plan.outputs.skip_push != 'true'";
const MERGE_GROUP_SKIP: &str = "needs.rust-merge-group.outputs.skip_push != 'true'";

fn repo(roots: &[&str], knob: bool) -> Result<RepoView, Box<dyn std::error::Error>> {
    repo_with(roots, knob, LINT)
}

fn repo_with(
    roots: &[&str],
    knob: bool,
    lints: &str,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!(
        "{}{lints}",
        if knob {
            "[ci]\nskip_push_after_merge_group = true\n\n"
        } else {
            ""
        }
    );
    let mut repo = view(roots, Some(config.as_bytes()))?;
    repo.files
        .insert(RepoPath::new("mise.toml")?, MISE.as_bytes().to_vec());
    if lints == LINT_OWN {
        crate::pipeline::pin_for_keys(&mut repo)?;
    } else {
        crate::pipeline::pin_helper(&mut repo, "0.1.103")?;
    }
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
        if *id == "lint-alint" {
            assert!(all[id].is_object(), "{id}");
        } else {
            assert!(all[id].is_null(), "{id}");
        }
    }
    let rust = &all["rust"];
    assert_eq!(rust["needs"], serde_json::json!(["rust-merge-group"]));
    assert!(rust["permissions"]["actions"].is_null(), "{rust}");
    assert!(
        rust["steps"]
            .as_array()
            .ok_or("steps")?
            .iter()
            .all(|step| step["name"] != "velnor-ci merge-group-passed"),
        "{rust}"
    );
    let alint_steps = all["lint-alint"]["steps"].as_array().ok_or("steps")?;
    let gated: Vec<_> = alint_steps
        .iter()
        .filter(|step| {
            matches!(
                step["name"].as_str(),
                Some("Check out" | "Install mise" | "Run scripts/alint-line-cap-probe.sh")
            )
        })
        .collect();
    assert_eq!(gated.len(), 3, "{alint_steps:?}");
    assert!(gated.iter().all(|step| {
        step["if"]
            .as_str()
            .unwrap_or_default()
            .contains(MERGE_GROUP_SKIP)
    }));
    assert!(
        all["required"]["needs"]
            .as_array()
            .ok_or("needs")?
            .contains(&serde_json::json!("lint-alint"))
    );
    assert!(all["required"].to_string().contains("lint-alint"));
    let steps = all["rust"]["steps"].as_array().ok_or("steps")?;
    let ask = steps
        .iter()
        .position(|step| step["name"] == "velnor-ci merge-group-passed")
        .ok_or("no merge-group-passed step")?;
    let folded = folded(&all)?;
    assert_eq!(folded.len(), 4, "{folded:?}");
    let first = steps
        .iter()
        .position(|step| step == folded[0])
        .ok_or("first folded step")?;
    assert!(ask < first, "ask at {ask}, first folded step at {first}");
    for step in folded {
        let when = step["if"].as_str().unwrap_or_default();
        assert!(when.contains(MERGE_GROUP_SKIP), "{step}");
        assert!(!when.contains("steps.merge_group"), "{step}");
    }
    Ok(())
}

#[test]
fn a_lookup_job_is_never_folded_into_the_rust_job() -> TestResult {
    let all = jobs(&["Cargo.toml"], true)?;
    let lookup = &all["rust-merge-group"];
    let steps = lookup["steps"].as_array().ok_or("steps")?;
    let names: Vec<_> = steps
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    assert!(names.contains(&"velnor-ci merge-group-passed"), "{names:?}");
    assert!(
        steps.iter().all(|step| !step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/checkout"))),
        "{lookup}"
    );
    assert!(lookup["needs"].is_null(), "{lookup}");
    let rust = all["rust"]["steps"].to_string();
    assert_eq!(rust.matches("merge-group-passed").count(), 0, "{rust}");
    Ok(())
}

#[test]
fn a_single_job_lint_job_of_its_own_waits_for_the_lookup_job_and_skips_every_step() -> TestResult {
    let all = crate::yaml_tree::document(&workflow(&repo_with(&["Cargo.toml"], true, LINT_OWN)?)?)?
        ["jobs"]
        .clone();
    for id in IDS {
        let job = &all[id];
        assert_eq!(
            job["needs"],
            serde_json::json!(["rust-merge-group"]),
            "{id}"
        );
        assert!(job["permissions"]["actions"].is_null(), "{id}: {job}");
        let steps = job["steps"].as_array().ok_or("steps")?;
        assert!(
            steps
                .iter()
                .all(|step| step["name"] != "velnor-ci merge-group-passed"),
            "{id}: {job}"
        );
        for step in steps {
            let when = step["if"].as_str().unwrap_or_default();
            assert!(when.contains(MERGE_GROUP_SKIP), "{id} {step}");
        }
        let when = job["if"].as_str().unwrap_or_default();
        assert!(when.contains("!cancelled()"), "{id}: {when}");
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
