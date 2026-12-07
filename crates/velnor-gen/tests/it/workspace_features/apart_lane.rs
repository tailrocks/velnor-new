// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_gen::GenerateError;
use velnor_model::RepoPath;
use velnor_rust::{DetectError, Reason, detect};

use super::repository;
use crate::facts::TestResult;
use crate::pipeline::{pin_helper, workflow};
use crate::yaml_tree::document;

const WORKSPACE: &str = "workspace_features = ['local-mode', 'test-support']\n";
const MANIFEST: &str =
    "[package]\nname = \"package-0\"\n[features]\nlocal-mode = []\ntest-support = []\n";
const LANE: &str = "[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['package-0']\nfilter = 'test(~local::)'\n";
const PARALLEL: &str = "job = 'parallel'\n";
const RUNNER: &str = "runner = 'ubuntu-26.04-arm'\nhosted = true\nneeds = ['docker']\n";
const ROOT_RUNNER: &str = "runner = 'ubuntu-26.04'\nhosted = true\nneeds = ['docker']\n";
const ROOT_RUNNER_CASED: &str = "runner = 'Ubuntu-26.04'\nhosted = true\nneeds = ['docker']\n";
const EXCLUSIVE: &str = "exclusive = true\n";
const LANE_JOB: &str = "rust-lane-local-mode";

fn rendered(config: &str, helper: &str) -> Result<Result<Value, String>, Box<dyn Error>> {
    let mut repo = repository(&["Cargo.toml"], &format!("{WORKSPACE}{config}"))?;
    repo.files
        .insert(RepoPath::new("Cargo.toml")?, MANIFEST.as_bytes().to_vec());
    pin_helper(&mut repo, helper)?;
    Ok(match workflow(&repo) {
        Ok(text) => Ok(document(&text)?["jobs"].clone()),
        Err(error) => Err(error.to_string()),
    })
}

fn refused_as_duplicate(config: &str) -> Result<bool, Box<dyn Error>> {
    let mut repo = repository(&["Cargo.toml"], &format!("{WORKSPACE}{config}"))?;
    repo.files
        .insert(RepoPath::new("Cargo.toml")?, MANIFEST.as_bytes().to_vec());
    Ok(matches!(
        detect(&repo),
        Err(DetectError::Invalid {
            reason: Reason::TestLaneDuplicatesWorkspaceFeatures { .. },
            ..
        })
    ))
}

fn machines(jobs: &Value) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for (id, job) in jobs.as_object().into_iter().flatten() {
        for step in job["steps"].as_array().into_iter().flatten() {
            if let Some(machine) = step["env"]["VELNOR_REPORT_MACHINE"].as_str() {
                found.push((id.clone(), machine.to_owned()));
            }
        }
    }
    found
}

fn runs(job: &Value, name: &str) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["name"].as_str().is_some_and(|n| n.starts_with(name)))
        .filter_map(|step| step["run"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn an_exclusive_parallel_lane_with_a_runner_renders_beside_workspace_features() -> TestResult {
    let config = format!("{LANE}{PARALLEL}{RUNNER}{EXCLUSIVE}");
    let jobs = rendered(&config, "0.1.123")??;
    assert_eq!(jobs[LANE_JOB]["runs-on"], "ubuntu-26.04-arm", "{jobs}");
    let tests = runs(&jobs["rust"], "Test");
    assert_ne!(tests.len(), 0);
    for run in &tests {
        assert!(
            run.contains("and not ((test(~local::)) and (package(=package-0)))"),
            "{run}"
        );
    }
    let guard = runs(&jobs[LANE_JOB], "Test lane guard");
    assert_eq!(guard.len(), 1, "{guard:?}");
    assert!(guard[0].contains("--features 'local-mode'"), "{}", guard[0]);
    assert!(
        guard[0].ends_with("--exclusive --workspace-features 'local-mode,test-support'"),
        "{}",
        guard[0]
    );
    Ok(())
}

#[test]
fn an_inline_lane_is_still_refused() -> TestResult {
    assert!(refused_as_duplicate(LANE)?);
    let error = rendered(LANE, "0.1.120")?.err().ok_or("accepted")?;
    assert!(
        error.contains("workspace_features already turns on"),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_parallel_lane_that_is_not_exclusive_is_still_refused() -> TestResult {
    assert!(refused_as_duplicate(&format!("{LANE}{PARALLEL}{RUNNER}"))?);
    Ok(())
}

#[test]
fn an_exclusive_parallel_lane_without_a_runner_is_still_refused() -> TestResult {
    assert!(refused_as_duplicate(&format!(
        "{LANE}{PARALLEL}{EXCLUSIVE}"
    ))?);
    Ok(())
}

#[test]
fn an_exclusive_parallel_lane_on_the_root_runner_is_refused() -> TestResult {
    assert!(refused_as_duplicate(&format!(
        "{LANE}{PARALLEL}{ROOT_RUNNER}{EXCLUSIVE}"
    ))?);
    assert!(refused_as_duplicate(&format!(
        "{LANE}{PARALLEL}{ROOT_RUNNER_CASED}{EXCLUSIVE}"
    ))?);
    Ok(())
}

#[test]
fn the_accepted_lane_is_refused_under_a_helper_older_than_0_1_120() -> TestResult {
    let config = format!("{LANE}{PARALLEL}{RUNNER}{EXCLUSIVE}");
    let repo = |helper: &str| -> Result<_, Box<dyn Error>> {
        let mut repo = repository(&["Cargo.toml"], &format!("{WORKSPACE}{config}"))?;
        repo.files
            .insert(RepoPath::new("Cargo.toml")?, MANIFEST.as_bytes().to_vec());
        pin_helper(&mut repo, helper)?;
        Ok(repo)
    };
    let error = workflow(&repo("0.1.119")?).err().ok_or("accepted")?;
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::ApartLaneHelperTooOld(_))
        ),
        "{error}"
    );
    assert!(error.to_string().contains("pin-helper 0.1.120"), "{error}");
    let own = config.replace("['local-mode']", "['local-mode', 'own']");
    assert!(rendered(&own, "0.1.123")?.is_ok());
    Ok(())
}

#[test]
fn an_apart_lane_is_refused_under_a_helper_older_than_0_1_123() -> TestResult {
    let config = format!("{LANE}{PARALLEL}{RUNNER}{EXCLUSIVE}");
    let mut repo = repository(&["Cargo.toml"], &format!("{WORKSPACE}{config}"))?;
    repo.files
        .insert(RepoPath::new("Cargo.toml")?, MANIFEST.as_bytes().to_vec());
    pin_helper(&mut repo, "0.1.122")?;
    let error = workflow(&repo).err().ok_or("accepted")?;
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::ApartWasteHelperTooOld(_))
        ),
        "{error}"
    );
    pin_helper(&mut repo, "0.1.123")?;
    assert!(workflow(&repo).is_ok());
    Ok(())
}

#[test]
fn only_the_report_step_of_an_apart_lane_names_its_machine() -> TestResult {
    let apart = rendered(&format!("{LANE}{PARALLEL}{RUNNER}{EXCLUSIVE}"), "0.1.123")??;
    assert_eq!(
        machines(&apart),
        [(LANE_JOB.to_owned(), "ubuntu-26.04-arm".to_owned())],
        "{apart}"
    );
    let own = format!("{LANE}{PARALLEL}{RUNNER}{EXCLUSIVE}").replace("['local-mode']", "['own']");
    let joined = rendered(&own.replace(EXCLUSIVE, ""), "0.1.123")??;
    assert_eq!(machines(&joined), [], "{joined}");
    Ok(())
}
