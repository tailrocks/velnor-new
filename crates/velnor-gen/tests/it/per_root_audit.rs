// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::facts::TestResult;
use crate::pipeline::{view, workflow};

const CONFIG: &str = "full_run = \"nightly\"\n[[workspace_groups]]\nname = \"tools\"\nroots = [\"tools/a\", \"tools/b\"]\n";
const ROOTS: &[&str] = &["Cargo.toml", "tools/a/Cargo.toml", "tools/b/Cargo.toml"];
const SPLIT_CONFIG: &[u8] = b"full_run = \"nightly\"\nshape = \"lint-test\"\n";

fn pinned(version: &str) -> Result<String, Box<dyn Error>> {
    let mut view = view(ROOTS, Some(CONFIG.as_bytes()))?;
    crate::pipeline::pin_helper(&mut view, version)?;
    workflow(&view)
}

#[test]
fn a_helper_with_the_per_root_audit_audits_each_unit_in_its_own_lane() -> TestResult {
    let text = pinned("0.1.102")?;
    assert!(!text.contains("rust-inputs-audit"), "{text}");
    let invocations = crate::archive::plain_invocations(&text);
    assert!(
        invocations.contains("run: velnor-ci inputs audit --root .\n"),
        "{invocations}"
    );
    assert_eq!(
        invocations
            .matches("run: velnor-ci inputs audit --root tools/a\n")
            .count(),
        1,
        "{invocations}"
    );
    assert!(!invocations.contains("--root tools/b"), "{invocations}");
    assert!(
        !invocations.contains("run: velnor-ci inputs audit\n"),
        "{invocations}"
    );
    Ok(())
}

#[test]
fn a_helper_of_0_1_101_keeps_the_separate_audit_job() -> TestResult {
    let text = pinned("0.1.101")?;
    assert!(text.contains("rust-inputs-audit:"), "{text}");
    assert!(!text.contains("inputs audit --root"), "{text}");
    Ok(())
}

#[test]
fn an_older_helper_keeps_the_separate_audit_job() -> TestResult {
    let text = pinned("0.1.100")?;
    assert!(text.contains("rust-inputs-audit:"), "{text}");
    assert!(!text.contains("inputs audit --root"), "{text}");
    Ok(())
}

#[test]
fn split_audit_needs_its_lint_reads_producer_and_runs_after_lint_failure_or_skip() -> TestResult {
    let mut view = view(&["Cargo.toml"], Some(SPLIT_CONFIG))?;
    crate::pipeline::pin_helper(&mut view, "0.1.126")?;
    let workflow_text = workflow(&view)?;
    let jobs = crate::yaml_tree::document(&workflow_text)?;
    let test_job = jobs
        .get("jobs")
        .and_then(|jobs| jobs.get("rust-test"))
        .ok_or("test job missing")?;
    assert_eq!(
        test_job.get("needs").map(crate::yaml_tree::Node::texts),
        Some(vec!["rust-plan", "rust-lint"])
    );
    assert!(
        test_job
            .get("if")
            .and_then(crate::yaml_tree::Node::text)
            .is_some_and(|condition| condition.contains("!cancelled()"))
    );
    let steps = test_job.get("steps").ok_or("test steps missing")?;
    assert!(
        steps
            .scalars()
            .iter()
            .any(|value| value.contains("needs.rust-lint.outputs.lint_reads_artifact_id"))
    );
    assert!(
        steps
            .scalars()
            .iter()
            .any(|value| value.contains("VELNOR_EVIDENCE_ARTIFACT_ID=\"${{ needs.rust-lint.outputs.lint_reads_artifact_id }}\" velnor-ci validate-artifact-id"))
    );
    Ok(())
}

#[test]
fn split_audit_before_the_lint_reads_floor_does_not_add_the_lint_dependency() -> TestResult {
    let mut view = view(&["Cargo.toml"], Some(SPLIT_CONFIG))?;
    crate::pipeline::pin_helper(&mut view, "0.1.125")?;
    let workflow_text = workflow(&view)?;
    let jobs = crate::yaml_tree::document(&workflow_text)?;
    let test_job = jobs
        .get("jobs")
        .and_then(|jobs| jobs.get("rust-test"))
        .ok_or("test job missing")?;
    assert_eq!(
        test_job.get("needs").map(crate::yaml_tree::Node::texts),
        Some(vec!["rust-plan"])
    );
    assert!(
        !test_job
            .get("steps")
            .ok_or("test steps missing")?
            .scalars()
            .iter()
            .any(|value| value.contains("lint_reads_artifact_id"))
    );
    Ok(())
}

#[test]
fn one_job_and_groups_have_no_lint_reads_need() -> TestResult {
    for shape in ["one-job", "groups"] {
        let config = format!("full_run = \"nightly\"\nshape = \"{shape}\"\n");
        let mut view = view(&["Cargo.toml"], Some(config.as_bytes()))?;
        crate::pipeline::pin_helper(&mut view, "0.1.126")?;
        let jobs = crate::yaml_tree::document(&workflow(&view)?)?;
        let rendered_jobs = jobs.get("jobs").ok_or("jobs missing")?;
        assert!(
            rendered_jobs.items().iter().all(|job| {
                !job.at(&["needs"])
                    .map(crate::yaml_tree::Node::texts)
                    .unwrap_or_default()
                    .contains(&"rust-lint")
            }),
            "{shape}"
        );
    }
    Ok(())
}
