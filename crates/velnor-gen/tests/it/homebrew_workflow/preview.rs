// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::helper_gates::TAP_HELPER;
use velnor_model::HOMEBREW_CONFIG_PATH;

use super::checks::{assert_token_and_secret_placement, steps_of};
use super::formula_check::{assert_formula_gates, assert_tap_named_formula};
use super::{TestResult, check_workflow, relock, render_check_sample, render_sample, tap};
use crate::golden::{load, samples};
use crate::yaml_tree::document;

#[test]
fn preview_and_conflicts_require_tap_helper() -> TestResult {
    let mut preview = load(&samples().join("homebrew-tap-preview"))?;
    relock(&mut preview, TAP_HELPER.patch() - 1)?;
    assert!(matches!(
        expected_files(&preview),
        Err(GenerateError::HomebrewHelperTooOld(_))
    ));
    relock(&mut preview, TAP_HELPER.patch())?;
    assert!(expected_files(&preview).is_ok());

    let mut conflicts_only = preview.clone();
    let cfg = "\
schema = 1
bot_app = \"acme-tap-bot\"

[[formula]]
name = \"widget\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
conflicts_with = [\"widget-other\"]

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"

[[formula]]
name = \"widget-other\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
bin = \"widget\"
conflicts_with = [\"widget\"]

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"
";
    conflicts_only
        .files
        .insert(HOMEBREW_CONFIG_PATH, cfg.as_bytes().to_vec());
    relock(&mut conflicts_only, TAP_HELPER.patch() - 1)?;
    assert!(matches!(
        expected_files(&conflicts_only),
        Err(GenerateError::HomebrewHelperTooOld(_))
    ));
    relock(&mut conflicts_only, TAP_HELPER.patch())?;
    assert!(expected_files(&conflicts_only).is_ok());
    Ok(())
}

#[test]
fn homebrew_tap_preview_workflows_satisfy_trust_and_token_contracts() -> TestResult {
    let (_, check_doc) = render_check_sample("homebrew-tap-preview")?;
    assert_eq!(check_doc["on"], serde_json::json!({ "pull_request": {} }));
    assert_eq!(
        check_doc["jobs"]["formula-checks"]["permissions"],
        serde_json::json!({ "contents": "read", "attestations": "read" })
    );
    let steps = steps_of(&check_doc, "formula-checks")?;
    for step in steps {
        let name = step["name"].as_str().unwrap_or_default();
        if name.starts_with("Uninstall ") {
            assert!(!step.to_string().contains("github.token"), "{name}");
        }
    }
    assert_formula_gates(
        steps,
        &[
            ("widget", &["widget-preview"][..]),
            ("widget-preview", &["widget"][..]),
        ],
    )?;

    let (_, update_doc) = render_sample("homebrew-tap-preview")?;
    assert_token_and_secret_placement(&update_doc)?;
    Ok(())
}

#[test]
fn trust_covers_the_conflict_component() -> TestResult {
    let mut view = load(&samples().join("homebrew-tap-preview"))?;
    let cfg = "\
schema = 1
bot_app = \"acme-tap-bot\"

[[formula]]
name = \"alpha\"
source = \"acme/widget\"
signer = \".github/workflows/preview.yml\"
tag = \"preview-{{ commit }}\"
bin = \"widget\"
channel = \"preview\"
conflicts_with = [\"beta\"]

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"

[[formula]]
name = \"beta\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
bin = \"widget\"
conflicts_with = [\"alpha\", \"gamma\"]

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"

[[formula]]
name = \"gamma\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
bin = \"widget\"
conflicts_with = [\"beta\"]

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"

[[formula]]
name = \"delta\"
source = \"acme/other\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
bin = \"other\"

[formula.platforms]
linux-x64 = \"other-x86_64-unknown-linux-musl.tar.gz\"
";
    view.files
        .insert(HOMEBREW_CONFIG_PATH, cfg.as_bytes().to_vec());
    let text = check_workflow(&view)?;
    let doc = document(&text)?;
    let steps = steps_of(&doc, "formula-checks")?;
    assert_formula_gates(
        steps,
        &[
            ("alpha", &["beta", "gamma"][..]),
            ("beta", &["alpha", "gamma"][..]),
            ("gamma", &["alpha", "beta"][..]),
            ("delta", &[][..]),
        ],
    )?;
    Ok(())
}

#[test]
fn preview_formula_named_tap_keeps_distinct_outputs() -> TestResult {
    let mut view = tap()?;
    relock(&mut view, TAP_HELPER.patch())?;
    let cfg = "\
schema = 1
bot_app = \"acme-tap-bot\"

[[formula]]
name = \"tap\"
source = \"acme/widget\"
signer = \".github/workflows/preview.yml\"
tag = \"preview-{{ commit }}\"
bin = \"widget\"
channel = \"preview\"

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"
";
    view.files
        .insert(HOMEBREW_CONFIG_PATH, cfg.as_bytes().to_vec());
    let text = check_workflow(&view)?;
    assert_tap_named_formula(&text, &document(&text)?)
}
