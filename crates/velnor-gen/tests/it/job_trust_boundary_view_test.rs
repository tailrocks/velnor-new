// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::TestResult;
use crate::job_trust_boundary_equality::{golden_verdict, load, publish_entries};
use crate::job_trust_boundary_exceptions::{Guard, entries, guard};
use crate::job_trust_boundary_view::view_matches;

const RELEASE_BIN: &str = "release-bin/release.yml";
const TWO_ROOTS: &str = "two-roots/ci.yml";
const QUALIFICATION_RUSTUP: &str = "${{ github.workspace }}/.velnor-mbx-cache-qualification/rustup";
const QUALIFICATION_CARGO: &str = "${{ github.workspace }}/.velnor-mbx-cache-qualification/cargo";

const ENV_VECTORS: [(&str, &str); 19] = [
    ("RUSTUP_TOOLCHAIN", "${{ github.workspace }}/tc"),
    ("MISE_GLOBAL_CONFIG_FILE", "${{ github.workspace }}/evil.toml"),
    ("MISE_SYSTEM_CONFIG_FILE", "${{ github.workspace }}/evil.toml"),
    ("MISE_TRUSTED_CONFIG_PATHS", "${{ github.workspace }}"),
    ("MISE_NO_CONFIG", "false"),
    ("CARGO_HOME", "${{ github.workspace }}/cargo"),
    ("RUSTUP_HOME", "${{ github.workspace }}/rustup"),
    ("MISE_RUSTUP_HOME", "${{ github.workspace }}/rustup"),
    ("MISE_CARGO_HOME", "${{ github.workspace }}/cargo"),
    ("RUSTUP_HOME", QUALIFICATION_RUSTUP),
    ("CARGO_HOME", QUALIFICATION_CARGO),
    ("MISE_RUSTUP_HOME", QUALIFICATION_RUSTUP),
    ("MISE_CARGO_HOME", QUALIFICATION_CARGO),
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_GLOBAL", "./.gitconfig"),
    ("HOME", "${{ github.workspace }}"),
    ("LD_LIBRARY_PATH", "./lib"),
    ("BASH_FUNC_git%%", "() { ./x; }"),
    ("RUSTC_WRAPPER", "./scripts/wrap.sh"),
];

fn sample(id: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let (name, file) = id.split_once('/').ok_or("id")?;
    let path = samples().join(name).join("expected/.github/workflows").join(file);
    Ok(crate::yaml_tree::document(&fs::read_to_string(path)?)?)
}

fn insert_after(workflow: &mut Value, job: &str, after: &str, step: Value) -> TestResult {
    let steps = workflow["jobs"][job]["steps"].as_array_mut().ok_or("steps")?;
    let index = steps.iter().position(|candidate| candidate["name"] == after).ok_or("anchor")?;
    steps.insert(index + 1, step);
    Ok(())
}

#[test]
fn an_unchanged_workflow_matches_its_view() -> TestResult {
    assert!(view_matches(RELEASE_BIN, &sample(RELEASE_BIN)?));
    assert!(view_matches(TWO_ROOTS, &sample(TWO_ROOTS)?));
    Ok(())
}

#[test]
fn a_workflow_without_a_committed_view_does_not_match() {
    assert!(!view_matches("declared-workflows/handwritten-caller.yml", &json!({"on": "push", "jobs": {}})));
}

#[test]
fn any_env_pair_at_any_level_changes_the_view() -> TestResult {
    for (name, value) in ENV_VECTORS {
        for level in ["workflow", "job", "step"] {
            let mut workflow = sample(RELEASE_BIN)?;
            match level {
                "workflow" => workflow["env"][name] = json!(value),
                "job" => workflow["jobs"]["release-pr"]["env"][name] = json!(value),
                _ => workflow["jobs"]["release-pr"]["steps"][0]["env"][name] = json!(value),
            }
            assert!(!view_matches(RELEASE_BIN, &workflow), "{name}={value} at the {level} level");
        }
    }
    Ok(())
}

#[test]
fn the_qualification_tool_home_on_the_release_pr_job_changes_the_view() -> TestResult {
    let mut workflow = sample(RELEASE_BIN)?;
    workflow["jobs"]["release-pr"]["env"] = json!({"RUSTUP_HOME": QUALIFICATION_RUSTUP, "CARGO_HOME": QUALIFICATION_CARGO});
    assert!(!view_matches(RELEASE_BIN, &workflow));
    Ok(())
}

#[test]
fn a_mise_action_step_changes_the_view() -> TestResult {
    let mut workflow = sample(RELEASE_BIN)?;
    let step = json!({"name": "Install tools", "uses": "jdx/mise-action@236a21c3b91f5db6d4e174b348674a0f0caac06d",
        "with": {"version": "2026.11.10", "cache": false}});
    insert_after(&mut workflow, "release-pr", "Check out", step)?;
    assert!(!view_matches(RELEASE_BIN, &workflow));
    Ok(())
}

#[test]
fn a_github_script_step_changes_the_view() -> TestResult {
    let mut workflow = sample(RELEASE_BIN)?;
    let step = json!({"name": "Pinned script", "uses": "actions/github-script@3a2844b7e9c422d3c10d287c895573f7108da1b3",
        "with": {"script": "await require('./scripts/release.js')({github, context})"}});
    insert_after(&mut workflow, "release-pr", "Check out", step)?;
    assert!(!view_matches(RELEASE_BIN, &workflow));
    Ok(())
}

#[test]
fn dropping_persist_credentials_changes_the_view() -> TestResult {
    let mut workflow = sample(TWO_ROOTS)?;
    let mut removed = 0;
    for job in workflow["jobs"].as_object_mut().ok_or("jobs")?.values_mut() {
        for step in job["steps"].as_array_mut().into_iter().flatten() {
            let is_checkout = step["uses"].as_str().is_some_and(|uses| uses.starts_with("actions/checkout@"));
            if is_checkout && step["with"].as_object_mut().and_then(|with| with.remove("persist-credentials")).is_some() {
                removed += 1;
            }
        }
    }
    assert!(removed > 0);
    assert!(!view_matches(TWO_ROOTS, &workflow));
    Ok(())
}

#[test]
fn a_local_reusable_call_with_write_permissions_changes_the_view() -> TestResult {
    let id = "declared-workflows/release-checks.yml";
    let mut workflow = sample(id)?;
    let job = workflow["jobs"].as_object_mut().and_then(|jobs| jobs.values_mut().find(|job| job["uses"].is_string())).ok_or("call")?;
    job["permissions"] = json!({"contents": "write", "pull-requests": "write"});
    assert!(!view_matches(id, &workflow));
    Ok(())
}

#[test]
fn an_added_job_changes_the_view() -> TestResult {
    let mut workflow = sample(RELEASE_BIN)?;
    workflow["jobs"]["extra"] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "true"}]});
    assert!(!view_matches(RELEASE_BIN, &workflow));
    Ok(())
}

#[test]
fn a_removed_job_changes_the_view() -> TestResult {
    let mut workflow = sample(RELEASE_BIN)?;
    workflow["jobs"].as_object_mut().ok_or("jobs")?.remove("release-pr");
    assert!(!view_matches(RELEASE_BIN, &workflow));
    Ok(())
}

#[test]
fn the_tools_save_exception_refuses_a_changed_job_environment() -> TestResult {
    let mut checked = 0;
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::ToolsSave)) {
        let (workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
        for (name, value) in ENV_VECTORS {
            let mut at_job = workflow.clone();
            at_job["jobs"][entry.job]["env"][name] = json!(value);
            assert!(!guard(&at_job, entry, &dir), "{}: {name}={value} at job", entry.workflow);
            let mut at_workflow = workflow.clone();
            at_workflow["env"][name] = json!(value);
            assert!(!guard(&at_workflow, entry, &dir), "{}: {name}={value} at workflow", entry.workflow);
        }
        checked += 1;
    }
    assert_eq!(checked, 9);
    Ok(())
}

#[test]
fn every_exception_refuses_a_workflow_whose_view_changed() -> TestResult {
    for entry in entries() {
        let (mut workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
        workflow["env"]["VELNOR_VIEW_PROBE"] = json!("1");
        assert!(!guard(&workflow, entry, &dir), "{} {}", entry.workflow, entry.job);
    }
    Ok(())
}

#[test]
fn renaming_a_workflow_refuses_every_exception_tied_to_it() -> TestResult {
    for entry in entries() {
        for (key, value) in [("name", "Renamed"), ("run-name", "Renamed run")] {
            let (mut workflow, dir) = load(entry)?;
            assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
            workflow[key] = json!(value);
            assert!(!guard(&workflow, entry, &dir), "{} {}: {key} changed", entry.workflow, entry.job);
        }
    }
    Ok(())
}

#[test]
fn a_workflow_run_target_that_names_another_workflow_changes_the_view() -> TestResult {
    let id = "velnor-new/rust-cache-trim.yml";
    let mut workflow = sample(id)?;
    assert!(view_matches(id, &workflow), "control");
    workflow["on"]["workflow_run"]["workflows"] = json!(["Build"]);
    assert!(!view_matches(id, &workflow));
    Ok(())
}

#[test]
fn a_changed_producer_job_refuses_the_publish_exception() -> TestResult {
    let entry = publish_entries().find(|entry| entry.job == "image-plain-svc-publish").ok_or("entry")?;
    let (workflow, dir) = load(entry)?;
    let cases = [
        ("/jobs/image-plain-svc-build/outputs/sums-plain-svc", "${{ steps.other.outputs.sums }}"),
        ("/jobs/image-plain-svc-build/outputs/live", "true"),
        ("/jobs/image-gate/outputs/ready", "true"),
        ("/jobs/image-gate/runs-on", "self-hosted"),
    ];
    for (pointer, value) in cases {
        let mut changed = workflow.clone();
        *changed.pointer_mut(pointer).ok_or(pointer)? = json!(value);
        assert!(!guard(&changed, entry, &dir), "{pointer}");
        assert!(golden_verdict(entry, &changed, &dir).is_err(), "{pointer}");
    }
    let mut unrelated = workflow;
    unrelated["jobs"]["image-plain-svc-advance"]["runs-on"] = json!("self-hosted");
    assert!(!guard(&unrelated, entry, &dir), "any changed job changes the view");
    Ok(())
}
