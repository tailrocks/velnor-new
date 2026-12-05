// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::legacy_label::legacy;
use serde_json::Value;
use velnor_model::{PackageName, RepoPath};

use super::hosted_docker::{
    BASE, EXCLUSIVE, HELPER, HOSTED, LANE_ID, SCOPED, default_test_runs, jobs_of, names, selections,
};
use crate::facts::TestResult;
use crate::feature_lanes::lane_view;
use crate::pipeline::workflow;

const LANE_STEP: &str = "Test (features: local-mode)";
const MIRROR_STEP: &str = "Configure the crates mirror";
const MIRROR: &str = "[crates_mirror]\nrunner = 'mirror-box'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n";
const FILTER: &str = "test(~local::) or binary(local_host_public)";

fn two_package_repo(config: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut repo = lane_view(HELPER, config)?;
    let metadata = repo
        .rust_metadata
        .get_mut(&RepoPath::new("Cargo.toml")?)
        .ok_or("no root metadata")?;
    let mut other = metadata.members[0].clone();
    other.name = PackageName::new("package-extra")?;
    metadata.members.push(other);
    Ok(repo)
}

fn two_package_jobs(config: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&workflow(&two_package_repo(config)?)?)?["jobs"].clone())
}

fn step_run(job: &Value, name: &str) -> Result<String, Box<dyn std::error::Error>> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|step| step["name"] == name)
        .and_then(|step| step["run"].as_str().map(str::to_owned))
        .ok_or_else(|| format!("no step {name}").into())
}

fn two_package_refusal(config: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    Ok(workflow(&two_package_repo(config)?)
        .err()
        .map(|error| error.to_string()))
}

fn refusal(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(workflow(&lane_view(HELPER, config)?)
        .err()
        .ok_or_else(|| format!("the configuration was accepted: {config}"))?
        .to_string())
}

fn count(job: &Value, prefix: &str) -> usize {
    names(job)
        .iter()
        .filter(|name| name.starts_with(prefix))
        .count()
}

#[test]
fn an_exclusive_lane_takes_tests_only_from_its_own_packages() -> TestResult {
    let jobs = two_package_jobs(&format!("{BASE}{HOSTED}{EXCLUSIVE}"))?;
    for run in default_test_runs(&jobs, "rust-root") {
        assert_eq!(
            selections(&run),
            [format!("($TEST_FILTER) and not ({SCOPED})")],
            "{run}"
        );
    }
    let lane = step_run(&jobs[LANE_ID], LANE_STEP)?;
    assert_eq!(
        selections(&lane),
        [format!("($TEST_FILTER) and ({SCOPED})")]
    );
    let guard = step_run(&jobs[LANE_ID], "Test lane guard (features: local-mode)")?;
    assert!(
        guard.ends_with(&format!("--filter '{SCOPED}' --exclusive")),
        "{guard}"
    );
    Ok(())
}

#[test]
fn an_exclusive_lane_over_two_packages_names_both() -> TestResult {
    let config = format!("{BASE}{HOSTED}{EXCLUSIVE}").replace(
        "packages = ['package-0']",
        "packages = ['package-0', 'package-extra']",
    );
    let jobs = two_package_jobs(&config)?;
    let scoped = format!("({FILTER}) and (package(=package-0) or package(=package-extra))");
    let lane = step_run(&jobs[LANE_ID], LANE_STEP)?;
    assert_eq!(
        selections(&lane),
        [format!("($TEST_FILTER) and ({scoped})")]
    );
    Ok(())
}

#[test]
fn an_exclusive_lane_with_a_feature_flag_is_refused_naming_the_flag() -> TestResult {
    let base = BASE.replace("features = ['local-mode']\n", "");
    for (flag, key) in [
        (
            "no_default_features = true\nfeatures = ['local-mode']\n",
            "no_default_features",
        ),
        ("all_features = true\n", "all_features"),
    ] {
        let message = refusal(&format!("{base}{flag}{EXCLUSIVE}"))?;
        assert!(
            message.contains("exclusive")
                && message.contains(key)
                && message.contains("the lane guard fails the job"),
            "{key}: {message}"
        );
    }
    Ok(())
}

#[test]
fn a_lane_on_the_mirror_runner_gets_the_mirror_and_a_lane_off_it_does_not() -> TestResult {
    let on_mirror = jobs_of(&format!(
        "runner = 'velnor-box'\n{MIRROR}{BASE}runner = 'mirror-box'\n"
    ))?;
    assert_eq!(count(&on_mirror["rust-root"], MIRROR_STEP), 0);
    assert_ne!(count(&on_mirror[LANE_ID], MIRROR_STEP), 0);
    let off_mirror = jobs_of(&format!(
        "runner = 'mirror-box'\n{MIRROR}{BASE}runner = 'velnor-box'\n"
    ))?;
    assert_ne!(count(&off_mirror["rust-root"], MIRROR_STEP), 0);
    assert_eq!(count(&off_mirror[LANE_ID], MIRROR_STEP), 0);
    Ok(())
}

#[test]
fn a_lane_uses_the_plan_tools_anchor_only_on_the_root_runner() -> TestResult {
    let anchor = "needs.rust-plan.outputs.tools_anchor";
    let other = jobs_of(&format!("{BASE}{HOSTED}"))?;
    assert!(other["rust-root"].to_string().contains(anchor));
    assert!(!other[LANE_ID].to_string().contains(anchor));
    let same = jobs_of(&legacy(&format!(
        "{BASE}runner = 'ubuntu-26.04'\nhosted = true\n"
    )))?;
    assert!(same[LANE_ID].to_string().contains(anchor));
    Ok(())
}

#[test]
fn a_trusted_runner_equal_to_a_lane_runner_is_refused() -> TestResult {
    for lane in ["velnor-box-trusted", "VELNOR-BOX-TRUSTED"] {
        let message = refusal(&format!(
            "runner = 'velnor-box'\ntrusted_runner = 'velnor-box-trusted'\n{BASE}runner = '{lane}'\n"
        ))?;
        assert!(message.contains("trusted_runner"), "{lane}: {message}");
    }
    Ok(())
}

#[test]
fn a_group_with_the_filter_of_an_exclusive_lane_is_refused() -> TestResult {
    let group = format!("[[test_groups]]\nname = 'database'\nroot = '.'\nfilter = '{FILTER}'\n");
    let message = refusal(&format!("{BASE}{HOSTED}{EXCLUSIVE}{group}"))?;
    assert!(
        message.contains("database") && message.contains("exclusive"),
        "{message}"
    );
    Ok(())
}

#[test]
fn a_group_with_the_filter_is_allowed_when_its_root_has_packages_outside_the_lane() -> TestResult {
    let group = format!("[[test_groups]]\nname = 'database'\nroot = '.'\nfilter = '{FILTER}'\n");
    let config = format!("{BASE}{HOSTED}{EXCLUSIVE}{group}");
    assert_eq!(two_package_refusal(&config)?, None);
    let covered = config.replace(
        "packages = ['package-0']",
        "packages = ['package-0', 'package-extra']",
    );
    let message = two_package_refusal(&covered)?.ok_or("the covering lane was accepted")?;
    assert!(message.contains("database"), "{message}");
    Ok(())
}
