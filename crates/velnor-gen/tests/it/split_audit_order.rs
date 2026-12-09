// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::base_save::{jobs, names, step};
use crate::facts::TestResult;

const SAVES: &[&str] = &[
    "velnor-ci inputs save",
    "Decide whether to save the build directory",
    "Save the target cache",
    "Record the target cache key",
];

const AUDIT: &str = "velnor-ci inputs audit --root .";

fn test_lane(helper: &str) -> Result<String, Box<dyn std::error::Error>> {
    jobs(helper, "shape = \"lint-test\"\n")?
        .into_iter()
        .find(|(id, _)| id == "rust-test")
        .map(|(_, lane)| lane)
        .ok_or_else(|| "no rust-test job".into())
}

fn split_lanes(helper: &str) -> Result<(String, String), Box<dyn std::error::Error>> {
    let jobs = jobs(helper, "shape = \"lint-test\"\n")?;
    let lint = jobs
        .iter()
        .find(|(id, _)| id == "rust-lint")
        .map(|(_, lane)| lane.clone())
        .ok_or("no rust-lint job")?;
    let test = jobs
        .into_iter()
        .find(|(id, _)| id == "rust-test")
        .map(|(_, lane)| lane)
        .ok_or("no rust-test job")?;
    Ok((lint, test))
}

fn grouped_jobs(helper: &str) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let mut view = crate::pipeline::view(
        &["Cargo.toml", "lab/Cargo.toml"],
        Some(b"shape = \"groups\"\n"),
    )?;
    crate::pipeline::pin_helper(&mut view, helper)?;
    Ok(crate::archive::jobs_of(&crate::pipeline::workflow(&view)?))
}

fn ruxel_view() -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let manifests = [
        "Cargo.toml",
        "crates/alpha/Cargo.toml",
        "crates/bravo/Cargo.toml",
        "crates/charlie/Cargo.toml",
        "crates/delta/Cargo.toml",
    ];
    let mut view = crate::pipeline::view(&manifests, Some(b"shape = \"lint-test\"\n"))?;
    let root = velnor_model::RepoPath::new("Cargo.toml")?;
    let mut members = Vec::new();
    for manifest in &manifests[1..] {
        let path = velnor_model::RepoPath::new(*manifest)?;
        let metadata = view
            .rust_metadata
            .remove(&path)
            .ok_or("workspace member metadata missing")?;
        members.extend(metadata.members);
    }
    view.rust_metadata
        .insert(root.clone(), velnor_model::RustMetadata { members });
    view.files.insert(
        root.clone(),
        b"[workspace]\nmembers = [\"crates/alpha\", \"crates/bravo\", \"crates/charlie\", \"crates/delta\"]\nresolver = \"3\"\n".to_vec(),
    );
    let clippy = velnor_model::RepoPath::new("clippy.toml")?;
    view.tracked_paths.insert(clippy.clone());
    view.files
        .insert(clippy, b"disallowed-methods = []\n".to_vec());
    Ok(view)
}

fn position(order: &[String], name: &str) -> Result<usize, Box<dyn std::error::Error>> {
    order
        .iter()
        .position(|candidate| candidate == name)
        .ok_or_else(|| format!("no step {name}").into())
}

#[test]
fn the_split_test_lane_audits_the_build_before_it_prunes_and_saves() -> TestResult {
    let lane = test_lane("0.1.116")?;
    let order = names(&lane);
    let audit = position(&order, AUDIT)?;
    for save in SAVES {
        assert!(audit < position(&order, save)?, "{save}: {order:?}");
    }
    Ok(())
}

#[test]
fn the_split_test_lane_saves_only_after_the_audit_passed() -> TestResult {
    let lane = test_lane("0.1.116")?;
    let saved = step(&lane, "velnor-ci inputs save").ok_or("missing save")?;
    assert!(
        saved.contains("steps.audit_1.outcome == ''success''"),
        "{saved}"
    );
    Ok(())
}

#[test]
fn a_helper_below_0_1_116_keeps_the_audit_after_the_saves_in_the_split_test_lane() -> TestResult {
    let lane = test_lane("0.1.115")?;
    let order = names(&lane);
    let audit = position(&order, AUDIT)?;
    assert!(
        position(&order, "Save the target cache")? < audit,
        "{order:?}"
    );
    Ok(())
}

#[test]
fn helper_0_1_126_transfers_lint_reads_into_the_split_test_audit() -> TestResult {
    let mut view = crate::pipeline::view(&["Cargo.toml"], Some(b"shape = \"lint-test\"\n"))?;
    crate::pipeline::pin_helper(&mut view, "0.1.127")?;
    let workflow = crate::pipeline::workflow(&view)?;
    let generated = crate::yaml_tree::document(&workflow)?;
    assert_eq!(
        generated["jobs"]["rust-test"]["needs"],
        serde_json::json!(["rust-plan", "rust-lint"])
    );
    let (lint, test) = split_lanes("0.1.127")?;
    assert!(
        lint.contains("velnor-ci inputs build -- cargo-clippy"),
        "{lint}"
    );
    let lint_steps = names(&lint);
    assert!(
        position(&lint_steps, "velnor-ci inputs reads export")?
            < position(&lint_steps, "Upload lint-job reads")?,
        "{lint_steps:?}"
    );
    assert!(lint.contains("actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9"));
    assert!(
        lint.contains("velnor-input-reads-root-a${{ github.run_attempt }}"),
        "{lint}"
    );
    assert!(test.contains("actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333"));
    assert!(
        test.contains("artifact-ids: '${{ needs.rust-lint.outputs.lint_reads_artifact_id }}'"),
        "{test}"
    );
    assert!(
        test.contains(
            "VELNOR_EVIDENCE_ARTIFACT_ID: '${{ needs.rust-lint.outputs.lint_reads_artifact_id }}'"
        ),
        "{test}"
    );
    assert!(
        test.contains("run: velnor-ci validate-artifact-id"),
        "{test}"
    );
    assert!(test.contains("--lint-reads velnor-lint-reads"), "{test}");
    let test_steps = names(&test);
    assert!(
        position(&test_steps, "Require lint-job reads artifact id")?
            < position(&test_steps, "Download lint-job reads")?,
        "{test_steps:?}"
    );
    assert!(
        position(&test_steps, "Download lint-job reads")? < position(&test_steps, AUDIT)?,
        "{test_steps:?}"
    );

    let groups = grouped_jobs("0.1.127")?;
    let group_lint = groups
        .iter()
        .find(|(id, _)| id == "rust-lint-root")
        .map(|(_, lane)| lane)
        .ok_or("no grouped lint job")?;
    let group_test = groups
        .iter()
        .find(|(id, _)| id == "rust-test-root")
        .map(|(_, lane)| lane)
        .ok_or("no grouped test build job")?;
    assert!(group_lint.contains("inputs reads export"), "{group_lint}");
    assert!(
        group_lint.contains("actions/upload-artifact@"),
        "{group_lint}"
    );
    assert!(
        group_test.contains("actions/download-artifact@"),
        "{group_test}"
    );
    assert!(group_test.contains("--lint-reads"), "{group_test}");
    let group_test_steps = names(group_test);
    assert!(
        position(&group_test_steps, "Download lint-job reads")?
            < position(&group_test_steps, AUDIT)?,
        "{group_test_steps:?}"
    );
    Ok(())
}

#[test]
fn helper_0_1_125_keeps_the_split_layout_without_lint_reads_artifacts() -> TestResult {
    let (lint, test) = split_lanes("0.1.125")?;
    assert!(!lint.contains("inputs reads export"), "{lint}");
    assert!(!lint.contains("Upload lint-job reads"), "{lint}");
    assert!(!test.contains("Download lint-job reads"), "{test}");
    assert!(!test.contains("--lint-reads"), "{test}");
    assert!(
        lint.contains("run: velnor-ci run -- cargo-clippy clippy --workspace --all-targets --locked --message-format=json-render-diagnostics -- -D warnings"),
        "{lint}"
    );
    Ok(())
}

#[test]
fn ruxel_workspace_split_lane_hands_lint_reads_to_the_root_audit() -> TestResult {
    for (helper, has_lint_reads) in [("0.1.126", true), ("0.1.125", false)] {
        let mut view = ruxel_view()?;
        crate::pipeline::pin_helper(&mut view, helper)?;
        let generated = crate::yaml_tree::document(&crate::pipeline::workflow(&view)?)?;
        let jobs = &generated["jobs"];
        assert!(jobs["rust-lint"].is_object(), "{helper}");
        assert!(jobs["rust-test"].is_object(), "{helper}");
        let lint = serde_json::to_string(&jobs["rust-lint"])?;
        let test = serde_json::to_string(&jobs["rust-test"])?;
        if has_lint_reads {
            assert_eq!(
                jobs["rust-test"]["needs"],
                serde_json::json!(["rust-plan", "rust-lint"])
            );
            assert!(lint.contains("inputs build -- cargo-clippy"), "{lint}");
            assert!(lint.contains("Upload lint-job reads"), "{lint}");
            assert!(test.contains("validate-artifact-id"), "{test}");
            assert!(test.contains("\"artifact-ids\""), "{test}");
            assert!(
                test.contains("needs.rust-lint.outputs.lint_reads_artifact_id"),
                "{test}"
            );
            assert!(test.contains("Download lint-job reads"), "{test}");
            assert!(test.contains(AUDIT), "{test}");
            assert!(test.contains("--lint-reads velnor-lint-reads"), "{test}");
        } else {
            assert!(!lint.contains("inputs reads export"), "{lint}");
            assert!(!lint.contains("Upload lint-job reads"), "{lint}");
            assert!(!test.contains("Download lint-job reads"), "{test}");
            assert!(!test.contains("--lint-reads"), "{test}");
        }
    }
    Ok(())
}

#[test]
fn reused_split_audit_admission_also_gates_the_lint_reads_download() -> TestResult {
    for reuse in [false, true] {
        let config = if reuse {
            "shape = \"lint-test\"\n[ci]\nreuse_pr_verdict = true\n"
        } else {
            "shape = \"lint-test\"\n"
        };
        let mut view = crate::pipeline::view(&["Cargo.toml"], Some(config.as_bytes()))?;
        crate::pipeline::pin_helper(&mut view, "0.1.127")?;
        let jobs = crate::yaml_tree::document(&crate::pipeline::workflow(&view)?)?;
        let steps = jobs["jobs"]["rust-test"]["steps"]
            .as_array()
            .ok_or("test steps missing")?;
        let condition = |name: &str| {
            steps
                .iter()
                .find(|step| step["name"] == name)
                .and_then(|step| step["if"].as_str())
                .ok_or_else(|| format!("condition missing for {name}"))
        };
        let audit = condition(AUDIT)?;
        assert_eq!(
            audit.contains("needs.rust-plan.outputs.reused"),
            reuse,
            "{audit}"
        );
        assert_eq!(condition("Require lint-job reads artifact id")?, audit);
        assert_eq!(condition("Download lint-job reads")?, audit);
    }
    Ok(())
}

#[test]
fn reused_split_audit_admission_gates_each_nested_root_lint_reads_step() -> TestResult {
    let mut view = crate::pipeline::view(
        &["Cargo.toml", "lab/Cargo.toml"],
        Some(b"shape = \"lint-test\"\n[ci]\nreuse_pr_verdict = true\n"),
    )?;
    crate::pipeline::pin_helper(&mut view, "0.1.127")?;
    let jobs = crate::yaml_tree::document(&crate::pipeline::workflow(&view)?)?;
    let steps = jobs["jobs"]
        .as_object()
        .and_then(|jobs| {
            jobs.values().find_map(|job| {
                let steps = job["steps"].as_array()?;
                steps
                    .iter()
                    .any(|step| step["name"] == "velnor-ci inputs audit --root lab")
                    .then_some(steps)
            })
        })
        .ok_or("test steps missing")?;
    let condition = |name: &str| {
        steps
            .iter()
            .find(|step| step["name"] == name)
            .and_then(|step| step["if"].as_str())
            .ok_or_else(|| format!("condition missing for {name}"))
    };
    let audit = condition("velnor-ci inputs audit --root lab")?;
    assert!(audit.contains("needs.rust-plan.outputs.reused"), "{audit}");
    assert_eq!(condition("Require lint-job reads artifact id")?, audit);
    assert_eq!(condition("Download lint-job reads")?, audit);
    Ok(())
}

#[test]
fn archive_build_waits_for_the_lint_reads_producer() -> TestResult {
    let mut view = crate::pipeline::view(&["Cargo.toml"], Some(b"shape = \"groups\"\n"))?;
    crate::pipeline::pin_helper(&mut view, "0.1.127")?;
    let jobs = crate::yaml_tree::document(&crate::pipeline::workflow(&view)?)?;
    let archive_build = jobs["jobs"]
        .as_object()
        .and_then(|jobs| {
            jobs.iter().find(|(_, job)| {
                job["steps"].as_array().is_some_and(|steps| {
                    steps.iter().any(|step| {
                        step["run"]
                            .as_str()
                            .is_some_and(|run| run.contains("nextest archive"))
                    })
                })
            })
        })
        .map(|(_, job)| job)
        .ok_or("no archive build job")?;
    assert_eq!(
        archive_build["needs"],
        serde_json::json!(["rust-plan", "rust-lint"])
    );
    Ok(())
}
