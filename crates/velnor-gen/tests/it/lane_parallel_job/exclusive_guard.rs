// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::RepoPath;

use super::hosted_docker::{BASE, EXCLUSIVE, HELPER, HOSTED, LANE_ID, jobs_of};
use crate::facts::TestResult;
use crate::feature_lanes::lane_view;
use crate::pipeline::workflow;

const MANIFEST: &[u8] = b"[package]\nname = \"package-0\"\n[features]\nlocal-mode = []\nw = []\n";

fn step<'a>(job: &'a Value, name: &str) -> Result<&'a Value, Box<dyn std::error::Error>> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|step| step["name"] == name)
        .ok_or_else(|| format!("no step {name}").into())
}

fn with_workspace_features(config: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let mut repo = lane_view(HELPER, &format!("workspace_features = ['w']\n{config}"))?;
    for root in ["Cargo.toml", "tools/Cargo.toml"] {
        repo.files.insert(RepoPath::new(root)?, MANIFEST.to_vec());
    }
    Ok(crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone())
}

#[test]
fn the_lane_guard_lists_the_default_build_with_the_workspace_features() -> TestResult {
    let jobs = with_workspace_features(&format!("{BASE}{HOSTED}{EXCLUSIVE}"))?;
    let run = step(&jobs[LANE_ID], "Test lane guard (features: local-mode)")?["run"]
        .as_str()
        .ok_or("no run")?
        .to_owned();
    assert!(
        run.ends_with(" --exclusive --workspace-features 'w'"),
        "{run}"
    );
    let plain = jobs_of(&format!("{BASE}{HOSTED}{EXCLUSIVE}"))?;
    let run = step(&plain[LANE_ID], "Test lane guard (features: local-mode)")?["run"]
        .as_str()
        .ok_or("no run")?;
    assert!(!run.contains("--workspace-features"), "{run}");
    Ok(())
}

#[test]
fn the_docker_check_of_a_lane_runs_under_the_package_gate_of_its_test_step() -> TestResult {
    let jobs = jobs_of(&format!("{BASE}{HOSTED}"))?;
    let lane = &jobs[LANE_ID];
    let check = step(lane, "Check that Docker answers")?["if"]
        .as_str()
        .ok_or("the docker check has no condition")?;
    let test = step(lane, "Test (features: local-mode)")?["if"]
        .as_str()
        .ok_or("the test step has no condition")?;
    assert!(
        test.contains("package-0") && check.contains("package-0"),
        "{check} | {test}"
    );
    Ok(())
}

#[test]
fn an_inline_exclusive_lane_is_refused_naming_the_key() -> TestResult {
    let inline = BASE.replace("job = 'parallel'\n", "");
    let error = workflow(&lane_view(HELPER, &format!("{inline}{EXCLUSIVE}"))?)
        .err()
        .ok_or("the inline exclusive lane was accepted")?
        .to_string();
    assert!(
        error.contains("test_lane.exclusive") && error.contains("job = \"parallel\""),
        "{error}"
    );
    Ok(())
}
