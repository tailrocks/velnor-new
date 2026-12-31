// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoPath;

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};

fn steps_of<'t>(text: &'t str, job: &str) -> Vec<&'t str> {
    let header = format!("  {job}:\n");
    let start = text
        .find(&header)
        .map_or(text.len(), |at| at + header.len());
    let body = &text[start..];
    body.lines()
        .take_while(|line| {
            !(line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':'))
        })
        .filter_map(|line| {
            line.strip_prefix("      - name: ")
                .or_else(|| line.strip_prefix("        name: "))
        })
        .collect()
}

fn with_preflight(view: &mut velnor_model::RepoView) -> TestResult {
    let marker = RepoPath::new(".velnor/preflight.toml")?;
    view.tracked_paths.insert(marker.clone());
    view.files.insert(marker, b"".to_vec());
    Ok(())
}

#[test]
fn a_tracked_marker_generates_one_fail_fast_job_that_gates_the_work_jobs() -> TestResult {
    let mut view = view(&["Cargo.toml"], None)?;
    pin_helper(&mut view, "0.1.143")?;
    with_preflight(&mut view)?;
    let text = workflow(&view)?;
    let rust_header = format!("  {}:\n", "rust");

    assert!(text.contains("  rust-plan:\n"), "{text}");
    assert!(text.contains("  rust-preflight:\n"), "{text}");
    assert!(text.contains(&rust_header), "{text}");
    let preflight = steps_of(&text, "rust-preflight");
    for expected in [
        "Check out",
        "Install velnor-ci 0.1.143",
        "Install tools",
        "Add Rust components",
        "velnor-ci check-metadata",
        "Format",
        "Check the lockfile",
    ] {
        assert!(
            preflight.contains(&expected),
            "missing {expected} in {preflight:?}"
        );
    }
    let jobs_before_steps = text
        .find("  rust-preflight:\n")
        .zip(text.find(&rust_header))
        .ok_or("missing jobs")?;
    let job_text = &text[jobs_before_steps.0..jobs_before_steps.1];
    assert!(
        job_text.contains("  rust-preflight:\n    if: "),
        "pre-flight starts without waiting for a work job: {job_text}"
    );
    let plan_text_start = text.find("  rust-plan:\n").ok_or("no plan job")?;
    let plan_text = &text[plan_text_start..jobs_before_steps.0];
    assert!(
        plan_text.contains("      - rust-preflight\n"),
        "the plan must wait for the pre-flight job: {plan_text}"
    );
    assert!(
        text.contains("        run: '. \"$VELNOR_EXEC\" run -- cargo-fmt --all --check'"),
        "{text}"
    );
    assert!(
        text.contains(
            "        run: '. \"$VELNOR_EXEC\" run -- cargo metadata --locked --format-version 1 > /dev/null'"
        ),
        "{text}"
    );
    let rust_job_start = text.find(&rust_header).ok_or("no rust job")?;
    let rust_job = &text[rust_job_start..];
    assert!(
        rust_job.contains("      - rust-preflight\n"),
        "rust must wait for the pre-flight job: {rust_job}"
    );
    let rust_steps = steps_of(&text, "rust");
    assert!(
        !rust_steps.contains(&"Format"),
        "format moved to pre-flight: {rust_steps:?}"
    );
    assert!(
        !rust_steps.contains(&"velnor-ci check-metadata"),
        "metadata check moved to pre-flight: {rust_steps:?}"
    );
    let preflight_count = text.matches("  rust-preflight:\n").count();
    assert_eq!(preflight_count, 1, "one pre-flight job replaces meta checks");
    Ok(())
}

#[test]
fn a_repository_without_the_marker_keeps_its_existing_jobs() -> TestResult {
    let mut view = view(&["Cargo.toml"], None)?;
    pin_helper(&mut view, "0.1.143")?;
    let text = workflow(&view)?;
    assert!(!text.contains("rust-preflight"), "{text}");
    let steps = steps_of(&text, "rust");
    assert!(steps.contains(&"velnor-ci check-metadata"), "{steps:?}");
    assert!(steps.contains(&"Format"), "{steps:?}");
    assert!(!steps.contains(&"Check the lockfile"), "{steps:?}");
    Ok(())
}
