// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_gen::io::recording_of;
use velnor_gen::{GenerateError, expected_with_notes, plan_generate};
use velnor_model::{RepoPath, RepoView, Timings};
use velnor_rust::{CONFIG_PATH, DetectError, METADATA_PATH, TIMINGS_PATH, render_timings};

use crate::facts::TestResult;
use crate::job_shape::timings;
use crate::pipeline::{pin_helper, view, workflow};

fn timed_view(timings: &str, config: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = view(&["Cargo.toml", "lab/Cargo.toml"], Some(config.as_bytes()))?;
    view.tracked_paths.insert(TIMINGS_PATH);
    view.files.insert(TIMINGS_PATH, timings.as_bytes().to_vec());
    Ok(view)
}

#[test]
fn a_committed_timings_entry_splits_only_its_own_root_and_the_config_names_the_verdict()
-> TestResult {
    let entry = r#"{"lab/Cargo.toml": {"lint_build_seconds": 10, "test_build_seconds": 20, "test_seconds": 4}}"#;
    let mut repo = timed_view(entry, "required_check = \"CI passed\"\n")?;
    pin_helper(&mut repo, "0.1.97")?;
    let text = workflow(&repo)?;
    let jobs: Vec<&str> = text
        .lines()
        .skip_while(|line| *line != "jobs:")
        .filter(|line| line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(':'))
        .collect();
    assert_eq!(
        jobs,
        [
            "  rust-plan:",
            "  rust-root:",
            "  rust-lint-lab:",
            "  rust-test-lab:",
            "  rust-inputs-audit:",
            "  rust-trim:",
            "  required:",
            "  cache:"
        ]
    );
    assert!(text.contains("  # lint and test jobs: the shorter build takes 10 s, longer than the 5 s a second job adds (#585)\n  rust-lint-lab:\n"), "{text}");
    assert!(text.contains("    name: CI passed\n"), "{text}");
    assert_eq!(text.matches("      - name: Install tools\n").count(), 4);
    assert!(!text.contains("install_args"), "{text}");
    let components: Vec<usize> = ["  rust-root:", "  rust-lint-lab:", "  rust-test-lab:"]
        .iter()
        .map(|job| {
            let start = text.find(job).unwrap_or(0);
            let end = text[start + 1..]
                .find("\n  rust-")
                .or_else(|| text[start + 1..].find("\n  required:"))
                .map_or(text.len(), |at| start + 1 + at);
            text[start..end]
                .matches("run: rustup component add clippy rustfmt")
                .count()
        })
        .collect();
    assert_eq!(components, [1, 1, 1]);

    let invalid = |path: RepoPath| {
        move |result: Result<BTreeMap<RepoPath, String>, GenerateError>| matches!(result, Err(GenerateError::Detect(DetectError::Invalid { path: p, .. })) if p == path)
    };
    for config in [
        "required_check = \"rust\"\n",
        "shape = \"two\"\n",
        "required_check = \"\"\n",
        "required_check = \"a\\u0007b\"\n",
    ] {
        let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
        pin_helper(&mut repo, "0.1.97")?;
        let result = expected_with_notes(&repo).map(|(files, _)| files);
        assert!(invalid(CONFIG_PATH)(result.clone()), "{config}: {result:?}");
    }
    Ok(())
}

#[test]
fn the_file_that_is_rendered_from_measured_timings_decides_the_shape_and_gives_the_reason()
-> TestResult {
    let measured = BTreeMap::from([(
        RepoPath::new("lab/Cargo.toml")?,
        Timings {
            test_binary_seconds: BTreeMap::from([("lab::bin/lab".to_owned(), 7)]),
            ..timings(10, 20, 8)
        },
    )]);
    let file = render_timings(&measured);
    assert!(file.ends_with("}\n"));
    let text = workflow(&timed_view(&file, "")?)?;
    assert!(
        text.contains("# lint and test jobs: the shorter build takes 10 s, longer than the 5 s a second job adds (#585)"),
        "{text}"
    );
    assert!(text.contains("  rust-lint-lab:"), "{text}");
    assert!(text.contains("  rust-test-lab:"), "{text}");
    assert!(text.contains("  rust-root:"), "{text}");
    Ok(())
}

const LAB: &str = r#"{"lab/Cargo.toml": {"lint_build_seconds": 10, "test_build_seconds": 20, "test_seconds": 4}}"#;
const GONE: &str =
    r#"{"gone/Cargo.toml": {"lint_build_seconds": 1, "test_build_seconds": 1, "test_seconds": 1}}"#;

/// The notes that are not the `shape = "auto"` note of an untimed root or the note about the
/// fixture's helper restoring the tools unverified.
fn without_auto_note(notes: &[String]) -> Vec<&str> {
    notes
        .iter()
        .map(String::as_str)
        .filter(|note| !note.starts_with("shape = \"auto\""))
        .filter(|note| !note.starts_with("the pinned velnor-ci restores the tools cache"))
        .collect()
}

fn untimed() -> Result<BTreeMap<RepoPath, String>, Box<dyn std::error::Error>> {
    Ok(
        expected_with_notes(&view(&["Cargo.toml", "lab/Cargo.toml"], Some(b""))?)
            .map(|(files, _)| files)?,
    )
}

#[test]
fn a_malformed_timings_file_is_named_and_the_default_shape_is_written() -> TestResult {
    for timings in [
        "{",
        r#"{"lab/Cargo.toml": {"lint_build_seconds": 1, "test_build_seconds": 1}}"#,
        r#"{"lab/Cargo.toml": {"lint_build_seconds": 1, "test_build_seconds": 1, "test_seconds": 1, "x": 1}}"#,
    ] {
        let (files, notes) = expected_with_notes(&timed_view(timings, "")?)?;
        assert_eq!(files, untimed()?, "{timings}");
        let ignored = without_auto_note(&notes);
        assert_eq!(ignored.len(), 1, "{timings}: {notes:?}");
        assert!(
            ignored[0].starts_with(".velnor/rust-ci-timings.json: ")
                && ignored[0].ends_with("; ignored"),
            "{notes:?}"
        );
    }
    Ok(())
}

#[test]
fn generate_names_a_malformed_timings_file_in_a_note_and_writes_the_default_shape() -> TestResult {
    let mut out = Vec::new();
    let mut view = timed_view("{", "")?;
    for (workspace, metadata) in view.rust_metadata.clone() {
        for manifest in
            std::iter::once(workspace).chain(metadata.members.into_iter().map(|m| m.manifest))
        {
            view.files.entry(manifest).or_default();
        }
    }
    let (mut files, _) = plan_generate(&view, &BTreeMap::new(), false, &mut out)?;
    files.remove(&METADATA_PATH);
    let text = String::from_utf8(out)?;
    assert!(
        text.lines().any(
            |line| line.starts_with("velnor-gen: .velnor/rust-ci-timings.json: ")
                && line.ends_with("; ignored")
        ),
        "{text}"
    );
    assert_eq!(files, untimed()?);
    Ok(())
}

#[test]
fn a_timings_entry_for_a_root_that_is_gone_is_ignored_and_the_others_still_count() -> TestResult {
    let both = format!("{{{},{}", &GONE[1..GONE.len() - 1], &LAB[1..]);
    let (files, notes) = expected_with_notes(&timed_view(&both, "")?)?;
    assert_eq!(
        without_auto_note(&notes),
        [
            ".velnor/rust-ci-timings.json: has times for gone/Cargo.toml, which is not a Cargo root of this repository; run `velnor-ci timings --repo owner/name` again; entry ignored"
        ]
    );
    assert_eq!(
        files,
        expected_with_notes(&timed_view(LAB, "")?).map(|(files, _)| files)?
    );
    assert_ne!(files, untimed()?);
    assert_eq!(
        expected_with_notes(&timed_view(GONE, "")?).map(|(files, _)| files)?,
        untimed()?
    );
    Ok(())
}

#[test]
fn recording_a_sample_reports_a_stale_timings_entry_to_its_output() -> TestResult {
    let mut out = Vec::new();
    let view = timed_view(GONE, "")?;
    recording_of(
        std::path::Path::new("/checkout"),
        view,
        BTreeMap::new(),
        &mut out,
    )?;
    let text = String::from_utf8(out)?;
    assert!(text.contains("gone/Cargo.toml"), "{text}");
    Ok(())
}
