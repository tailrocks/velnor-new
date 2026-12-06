// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::legacy_label::legacy;
use std::error::Error;

use velnor_gen::{GenerateError, expected_with_notes};
use velnor_model::{
    PackageName, RepoPath, RepoView, RustMetadata, RustPackage, Target, TargetKind, TargetName,
};
use velnor_render::Rule;
use velnor_rust::{CONFIG_PATH, DetectError};

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) const HELPER_LOCK: &[u8] =
    include_bytes!("../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock");

const WORKFLOW: &str = ".github/workflows/ci.yml";

pub(crate) fn view(roots: &[&str], config: Option<&[u8]>) -> Result<RepoView, Box<dyn Error>> {
    let mut view = RepoView::default();
    for (index, root) in roots.iter().enumerate() {
        let manifest = RepoPath::new(*root)?;
        view.tracked_paths
            .insert(manifest.sibling(&RepoPath::new("Cargo.lock")?));
        view.tracked_paths.insert(manifest.clone());
        let member = RustPackage {
            name: PackageName::new(format!("package-{index}"))?,
            version: Some("0.1.0".to_owned()),
            manifest: manifest.clone(),
            dependencies: Vec::new(),
            targets: vec![Target {
                name: TargetName::new("it")?,
                kinds: vec![TargetKind::Test],
                tests: true,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            }],
        };
        view.rust_metadata.insert(
            manifest,
            RustMetadata {
                members: vec![member],
            },
        );
    }
    let mise = RepoPath::new("mise.toml")?;
    view.tracked_paths.insert(mise.clone());
    view.files.insert(
        mise,
        b"[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n"
            .to_vec(),
    );
    crate::facts::lock_pinned_tools(&mut view)?;
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    view.tracked_paths.insert(lock.clone());
    view.files
        .insert(lock, String::from_utf8(HELPER_LOCK.to_vec())?.into_bytes());
    if let Some(bytes) = config {
        let path = RepoPath::new(".velnor/rust-ci.toml")?;
        view.tracked_paths.insert(path.clone());
        view.files.insert(path, bytes.to_vec());
        pin_for_keys(&mut view)?;
    }
    Ok(view)
}

const PRIVATE_KEYS_PIN: u64 = 125;

fn names_private_sources(view: &RepoView) -> bool {
    view.files
        .get(&velnor_rust::CONFIG_PATH)
        .is_some_and(|bytes| String::from_utf8_lossy(bytes).contains("[private_sources]"))
}

pub(crate) fn private_floor(version: &str) -> String {
    let below = version
        .strip_prefix("0.1.")
        .and_then(|patch| patch.parse::<u64>().ok())
        .is_some_and(|patch| patch < PRIVATE_KEYS_PIN);
    if below {
        format!("0.1.{PRIVATE_KEYS_PIN}")
    } else {
        version.to_owned()
    }
}

pub(crate) fn pin_helper(view: &mut RepoView, version: &str) -> Result<(), Box<dyn Error>> {
    let version = if names_private_sources(view) {
        private_floor(version)
    } else {
        version.to_owned()
    };
    view.files.insert(
        velnor_rust::LOCK_PATH,
        String::from_utf8(HELPER_LOCK.to_vec())?
            .replace("0.1.81", &version)
            .into_bytes(),
    );
    Ok(())
}

/// Raises the default pin to the first release that parses every key the config writes, so a
/// test that writes a newer key does not trip the key gate. A test that checks a refusal pins
/// after construction.
pub(crate) fn pin_for_keys(view: &mut RepoView) -> Result<(), Box<dyn Error>> {
    if let Some((major, minor, patch)) = velnor_gen::required_helper(view) {
        let lock = view
            .files
            .get(&velnor_rust::LOCK_PATH)
            .ok_or("no helper lock")?;
        let text =
            String::from_utf8(lock.clone())?.replace("0.1.81", &format!("{major}.{minor}.{patch}"));
        view.files.insert(velnor_rust::LOCK_PATH, text.into_bytes());
    }
    Ok(())
}

/// The same repository pinned to the first helper release whose delta cleanup ships
/// (tools-v0.1.102), so the cleanup workflow renders with the delta layer.
pub(crate) fn with_deltas(mut view: RepoView) -> Result<RepoView, Box<dyn Error>> {
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    let text = String::from_utf8(view.files.remove(&lock).ok_or("no helper lock")?)?;
    view.files
        .insert(lock, text.replace("0.1.81", "0.1.102").into_bytes());
    Ok(view)
}

pub(crate) fn workflow(view: &RepoView) -> Result<String, Box<dyn Error>> {
    let mut locked = view.clone();
    crate::facts::lock_pinned_tools(&mut locked)?;
    let mut files = expected_with_notes(&locked).map(|(files, _)| files)?;
    files.remove(&velnor_render::DELTA_CLEANUP_PATH);
    let text = files
        .remove(&RepoPath::new(WORKFLOW)?)
        .ok_or("the workflow was not rendered")?;
    if !files.is_empty() {
        return Err(format!("unexpected files: {:?}", files.keys()).into());
    }
    Ok(text)
}

#[test]
fn two_cargo_roots_render_a_job_each_and_a_verdict_job_that_needs_both() -> TestResult {
    let text = workflow(&view(&["Cargo.toml", "lab/Cargo.toml"], None)?)?;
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
            "  rust-lab:",
            "  rust-inputs-audit:",
            "  rust-trim:",
            "  required:",
            "  cache:"
        ]
    );
    assert!(text.contains(
        "  rust-lab:\n    needs:\n      - rust-plan\n      - rust-inputs-audit\n    if: '${{ (github.event_name != ''pull_request'' || (startsWith(github.ref, ''refs/pull/'') && github.event.pull_request.state != ''closed'')) && (!cancelled() && needs.rust-plan.result == ''success'' && needs.rust-plan.outputs.rust_lab_mode != ''none'') && (needs.rust-inputs-audit.result == ''success'' || needs.rust-inputs-audit.result == ''skipped'') }}'\n"
    ));
    assert!(text.contains(
        "    needs:\n      - rust-plan\n      - rust-root\n      - rust-lab\n      - rust-inputs-audit\n    if: '${{ (github.event_name != ''pull_request'' || (startsWith(github.ref, ''refs/pull/'') && github.event.pull_request.state != ''closed'')) && (always()) }}'\n"
    ));
    Ok(())
}

#[test]
fn the_config_file_sets_runner_time_limit_and_excluded_roots() -> TestResult {
    let config = b"runner = \"self-hosted\"\ntimeout_minutes = 12\nexclude = [\"lab/\"]\n";
    let text = workflow(&view(&["Cargo.toml", "lab/Cargo.toml"], Some(config))?)?;
    assert!(text.contains(&legacy("    runs-on: '${{ (!startsWith(github.event_name, ''pull_request'') || github.event.pull_request.head.repo.full_name == github.repository) && ''self-hosted'' || ''ubuntu-26.04'' }}'\n    timeout-minutes: 12\n")));
    let format = step_named(&text, "Format");
    assert!(format.contains("!cancelled() && steps.restored.outcome == ''success'' && steps.plan.outcome == ''success'' && (steps.replan.outputs.rust_root_mode || steps.plan.outputs.rust_root_mode) != ''none''"));
    assert!(format.contains(r#""$VELNOR_EXEC" run -- cargo-fmt --all --check'"#));
    assert!(!text.contains("lab"));
    Ok(())
}

#[test]
fn values_yaml_or_cargo_would_misread_are_quoted_or_kept_out_of_arguments() -> TestResult {
    let roots = [
        "-bad/Cargo.toml",
        "it's crates/Cargo.toml",
        "odd\u{ffff}/Cargo.toml",
    ];
    let text = workflow(&view(&roots, Some(b"runner = \"on\"\n"))?)?;
    assert!(text.contains(&legacy("&& ''on'' || ''ubuntu-26.04'' }}'\n")));
    let formats: Vec<&str> = text
        .split("\n      - ")
        .filter(|step| step.lines().any(|line| line.trim() == "name: Format"))
        .collect();
    assert_eq!(formats.len(), 3, "{formats:?}");
    let format_command = r#""$VELNOR_EXEC" run -- cargo-fmt --all --check'"#;
    for directory in ["'-bad'", "'it''s crates'", "\"odd\\uffff\""] {
        let rendered = format!("working-directory: {directory}");
        assert!(
            formats
                .iter()
                .any(|step| step.contains(&rendered) && step.contains(format_command)),
            "{directory} must be in its Format step: {formats:?}"
        );
    }
    assert_eq!(
        text.matches(r#""$VELNOR_EXEC" run -- cargo-fmt --all --check'"#)
            .count(),
        3
    );
    for run in text
        .lines()
        .filter(|line| line.trim_start().starts_with("run:"))
        .filter(|line| !line.contains("--target-dir") && !line.contains("--root-target"))
    {
        assert!(
            !["bad", "crates", "odd"]
                .iter()
                .any(|root| run.contains(root)),
            "{run}"
        );
    }
    Ok(())
}

fn step_named(text: &str, name: &str) -> String {
    text.split("\n      - ")
        .find(|step| {
            step.lines()
                .any(|line| line.trim() == format!("name: {name}"))
        })
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn expression_syntax_in_repository_values_is_never_evaluated_by_github() -> TestResult {
    let root = "a${{ github.event.pull_request.title }}/Cargo.toml";
    let config = b"full_run = \"off\"\n";
    let mut unsaved = view(&[root], Some(config))?;
    unsaved
        .files
        .insert(RepoPath::new(".velnor/rust-ci.lock")?, HELPER_LOCK.to_vec());
    let Err(GenerateError::Rules(violations)) = expected_with_notes(&unsaved) else {
        return Err("a root named with expression syntax was rendered".into());
    };
    assert!(
        violations
            .iter()
            .any(|violation| violation.rule == Rule::ExpressionInRun),
        "{violations:?}"
    );
    assert!(
        violations
            .iter()
            .all(|violation| violation.rule == Rule::ExpressionInRun),
        "{violations:?}"
    );
    Ok(())
}

#[test]
fn an_invalid_config_is_rejected() -> TestResult {
    let cases: [&[u8]; 11] = [
        b"runnr = \"ubuntu-26.04\"\n",
        b"exclude = [\"lba\"]\n",
        b"runner = \n",
        b"runner = \"\xff\"\n",
        b"timeout_minutes = 0\n",
        b"timeout_minutes = 361\n",
        b"exclude = [\"../lab\"]\n",
        b"runner = \"macos-13\"\n",
        b"runner = \"macos-14-large\"\n",
        b"runner = \"macos-15-intel\"\n",
        b"runner = \"windows-latest\"\n",
    ];
    for config in cases {
        let result =
            expected_with_notes(&view(&["Cargo.toml"], Some(config))?).map(|(files, _)| files);
        assert!(
            matches!(
                &result,
                Err(GenerateError::Detect(DetectError::Invalid { path, .. })) if *path == CONFIG_PATH
            ),
            "{:?} gave {result:?}",
            String::from_utf8_lossy(config)
        );
    }
    Ok(())
}

#[test]
fn a_repository_without_a_cargo_root_with_members_has_no_rust_job() -> TestResult {
    let mut memberless = view(&["Cargo.toml"], None)?;
    for metadata in memberless.rust_metadata.values_mut() {
        metadata.members.clear();
    }
    let cases = [
        view(&[], None)?,
        view(&["lab/Cargo.toml"], Some(b"exclude = [\"lab\"]\n"))?,
        view(&["Cargo.toml"], Some(b"exclude = [\"Cargo.toml\"]\n"))?,
        memberless,
    ];
    for case in cases {
        let files = expected_with_notes(&case).map(|(files, _)| files)?;
        for (path, text) in &files {
            if path.as_str().starts_with(".github/workflows/") {
                assert!(
                    !text.lines().any(|line| line == "  rust:"),
                    "{path} has a rust job"
                );
            }
        }
    }
    Ok(())
}
