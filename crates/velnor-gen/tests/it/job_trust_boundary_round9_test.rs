// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::golden::{sample_dirs, samples};
use crate::io::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_exceptions::{Check, listed_and_allowed};
use crate::job_trust_boundary_update_guard::{config_files_setting_update_switches, update_allowed};
use crate::job_trust_boundary_view::{DROPPED, KEPT_JOB, KEPT_STEP, KEPT_WORKFLOW, repository_workflows, trust_view, view_matches};

fn sample(id: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let (name, file) = id.split_once('/').ok_or("id")?;
    let path = samples().join(name).join("expected/.github/workflows").join(file);
    Ok(crate::yaml_tree::document(&fs::read_to_string(path)?)?)
}

fn all_workflows() -> Result<Vec<(String, Value)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for dir in sample_dirs(&samples())? {
        let Ok(files) = fs::read_dir(dir.join("expected/.github/workflows")) else {
            continue;
        };
        for file in files {
            let path = file?.path();
            let id = format!("{}/{}", dir.file_name().ok_or("sample")?.to_string_lossy(), path.file_name().ok_or("file")?.to_string_lossy());
            found.push((id, crate::yaml_tree::document(&fs::read_to_string(&path)?)?));
        }
    }
    for (id, path) in repository_workflows() {
        found.push((id, crate::yaml_tree::document(&fs::read_to_string(path)?)?));
    }
    Ok(found)
}

#[test]
fn a_job_level_continue_on_error_on_a_verification_job_changes_the_view() -> TestResult {
    for (id, job) in [("release-host-archive/release.yml", "verify-host"), ("release-bin-attest/release.yml", "verify-app")] {
        let mut workflow = sample(id)?;
        assert!(view_matches(id, &workflow), "{id}: control");
        workflow["jobs"][job]["continue-on-error"] = json!(true);
        assert!(!view_matches(id, &workflow), "{id} {job}");
    }
    Ok(())
}

#[test]
fn every_job_and_workflow_key_changes_the_view() -> TestResult {
    let id = "release-host-archive/release.yml";
    let job = "verify-host";
    let job_changes = [
        ("runs-on", json!(["self-hosted", "velnor"])),
        ("continue-on-error", json!(true)),
        ("cache-mode", json!("write")),
        ("timeout-minutes", json!(600)),
        ("concurrency", json!({"group": "x"})),
        ("snapshot", json!("velnor-image")),
        ("services", json!({"svc": {"image": "ghcr.io/acme/svc:pr"}})),
    ];
    for (key, value) in job_changes {
        let mut workflow = sample(id)?;
        workflow["jobs"][job][key] = value;
        assert!(!view_matches(id, &workflow), "job {key}");
    }
    for (key, value) in [("concurrency", json!({"group": "x"})), ("cache-mode", json!("write"))] {
        let mut workflow = sample(id)?;
        workflow[key] = value;
        assert!(!view_matches(id, &workflow), "workflow {key}");
    }
    let mut workflow = sample(id)?;
    workflow["on"]["pull_request_target"] = json!({});
    assert!(!view_matches(id, &workflow), "workflow on");
    Ok(())
}

#[test]
fn the_view_keeps_every_key_that_is_not_dropped() -> TestResult {
    for (id, workflow) in all_workflows()? {
        let view = trust_view(&workflow);
        let kept = |level: &str, key: &str| !DROPPED.contains(&(level, key));
        for key in workflow.as_object().ok_or("workflow")?.keys().filter(|key| kept("workflow", key)) {
            assert!(view.get(key).is_some(), "{id}: workflow key {key}");
        }
        for (job_id, job) in workflow["jobs"].as_object().ok_or("jobs")? {
            for key in job.as_object().ok_or("job")?.keys().filter(|key| kept("job", key)) {
                assert!(view["jobs"][job_id].get(key).is_some(), "{id}: {job_id} key {key}");
            }
            for (index, step) in job["steps"].as_array().into_iter().flatten().enumerate() {
                for key in step.as_object().ok_or("step")?.keys().filter(|key| kept("step", key)) {
                    assert!(view["jobs"][job_id]["steps"][index].get(key).is_some(), "{id}: {job_id} step {index} key {key}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn every_golden_key_is_kept_or_dropped() -> TestResult {
    let mut unknown = BTreeSet::new();
    for (id, workflow) in all_workflows()? {
        let known = |level: &str, key: &str, kept: &[&str]| kept.contains(&key) || DROPPED.contains(&(level, key));
        for key in workflow.as_object().ok_or("workflow")?.keys().filter(|key| *key != "jobs") {
            if !known("workflow", key, KEPT_WORKFLOW) {
                unknown.insert(format!("{id}: workflow key {key}"));
            }
        }
        for job in workflow["jobs"].as_object().ok_or("jobs")?.values() {
            for key in job.as_object().ok_or("job")?.keys().filter(|key| *key != "steps") {
                if !known("job", key, KEPT_JOB) {
                    unknown.insert(format!("{id}: job key {key}"));
                }
            }
            for step in job["steps"].as_array().into_iter().flatten() {
                for key in step.as_object().ok_or("step")?.keys() {
                    if !known("step", key, KEPT_STEP) {
                        unknown.insert(format!("{id}: step key {key}"));
                    }
                }
            }
        }
    }
    assert!(unknown.is_empty(), "keys that are neither kept nor dropped: {unknown:?}");
    Ok(())
}

fn scratch(name: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = std::env::temp_dir().join(format!("velnor-trust-round9-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root)?;
    Ok(root)
}

#[test]
fn a_cargo_or_nextest_config_that_sets_an_update_switch_is_found() -> TestResult {
    let root = scratch("config")?;
    for (file, text) in [
        (".cargo/config.toml", "[env]\nUPDATE_GOLDENS = { value = \"1\", force = true }\n"),
        (".cargo/config", "[env]\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n"),
        (".config/nextest.toml", "[profile.default.env]\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n"),
        ("crates/a/.cargo/config.toml", "[env]\nUPDATE_GOLDENS = \"1\"\n"),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().ok_or("parent")?)?;
        fs::write(path, text)?;
    }
    let clean = root.join("crates/b/.cargo/config.toml");
    fs::create_dir_all(clean.parent().ok_or("parent")?)?;
    fs::write(&clean, "[env]\nRUST_LOG = \"info\"\n")?;
    let found = config_files_setting_update_switches(&root);
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(!found.contains(&clean));
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn no_config_file_of_the_repository_sets_an_update_switch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_eq!(config_files_setting_update_switches(&root), Vec::<PathBuf>::new());
}

#[test]
fn the_update_switches_are_refused_under_ci() {
    assert_eq!(update_allowed(Some(OsStr::new("1")), false), Ok(true));
    assert_eq!(update_allowed(None, true), Ok(false));
    assert_eq!(update_allowed(Some(OsStr::new("0")), true), Ok(false));
    assert!(update_allowed(Some(OsStr::new("1")), true).is_err());
}

#[test]
fn every_generated_repository_workflow_has_a_view() -> TestResult {
    let workflows = repository_workflows();
    assert!(workflows.len() >= 5, "{workflows:?}");
    for (id, path) in workflows {
        let workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
        assert!(view_matches(&id, &workflow), "{id}");
    }
    Ok(())
}

#[test]
fn the_generated_repository_workflows_have_no_unlisted_violation() -> TestResult {
    let (_, allowed) = listed_and_allowed(Check::Ordered)?;
    let mut unlisted = BTreeSet::new();
    for (id, path) in repository_workflows() {
        for violation in violations(&fs::read_to_string(path)?)? {
            let key = format!("{id}: {violation}");
            if !allowed.contains(&key) {
                unlisted.insert(key);
            }
        }
    }
    assert!(unlisted.is_empty(), "{unlisted:?}");
    Ok(())
}

#[test]
fn a_services_credential_of_the_job_token_is_a_token() -> TestResult {
    let build = json!({"name": "build", "run": "make test"});
    let services = |password: &str| json!({"db": {"image": "ghcr.io/acme/db:pr", "credentials": {"username": "x", "password": password}}});
    for password in ["${{ github.token }}", "${{ GITHUB.TOKEN }}", "${{ github['token'] }}"] {
        let workflow = json!({"jobs": {"j": {"services": services(password), "steps": [build.clone()]}}});
        assert_eq!(violations(&workflow.to_string())?, vec!["j: \"build\" carries a token".to_owned()], "{password}");
    }
    let control = json!({"jobs": {"j": {"services": services("${{ vars.REGISTRY_PASSWORD }}"), "steps": [build]}}});
    assert_eq!(violations(&control.to_string())?, Vec::<String>::new());
    Ok(())
}
