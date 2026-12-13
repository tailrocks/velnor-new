// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_gen::{Drift, TAP_HELPER, expected_files, expected_over, plan_generate};
use velnor_model::{
    HOMEBREW_CHECK_WORKFLOW_PATH, HOMEBREW_CONFIG_PATH, HOMEBREW_WORKFLOW_PATH,
};

use super::checks::{
    TestResult, assert_permissions_and_environments, assert_token_and_secret_placement, steps_of,
};
use super::wiring::{assert_artifact_handoff_and_steps, assert_concurrency_and_expressions, eval_bool};
use super::{on_disk, relock, render_check_sample, render_sample, taken, tap};
use crate::golden::{load, samples};
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::document;

const CASK_ONLY: &str = "\
schema = 1
bot_app = \"acme-tap-bot\"

[[cask]]
name = \"widget\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
app = \"Widget.app\"
desc = \"Widget app\"
homepage = \"https://acme.example\"

[cask.platforms]
macos-arm64 = \"widget-{{ version }}-arm64.zip\"
";

const SHARED_TOKEN: &str = "\
schema = 1
bot_app = \"acme-tap-bot\"

[[formula]]
name = \"widget\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"

[formula.platforms]
linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"

[[cask]]
name = \"widget\"
source = \"acme/widget\"
signer = \".github/workflows/release.yml\"
tag = \"v{{ version }}\"
app = \"Widget.app\"
desc = \"Widget app\"
homepage = \"https://acme.example\"

[cask.platforms]
macos-arm64 = \"widget-{{ version }}-arm64.dmg\"
";

#[test]
fn homebrew_tap_cask_update_workflow_supports_cask_and_concurrency() -> TestResult {
    let (text, doc) = render_sample("homebrew-tap-cask")?;
    assert!(!text.contains("tailrocks/homebrew"));
    assert_permissions_and_environments(&doc)?;
    assert_token_and_secret_placement(&doc)?;
    assert_concurrency_and_expressions(&doc)?;
    assert_artifact_handoff_and_steps(&doc)?;

    let (refs, dangling) = dangling_refs(&doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    let inputs = &doc["on"]["workflow_dispatch"]["inputs"];
    assert!(inputs["cask"].is_object());
    assert!(inputs["formula"].is_object());
    assert!(inputs["tag"].is_object());
    Ok(())
}

#[test]
fn cask_only_check_workflow_emits_only_linux_safe_cask_gates() -> TestResult {
    let (text, doc) = render_check_sample("homebrew-tap-cask")?;
    assert!(!text.contains("brew install --cask"), "{text}");
    assert!(!text.contains("brew trust"), "{text}");
    assert!(!text.contains("sudo apt-get"), "{text}");
    let (refs, dangling) = dangling_refs(&doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    let steps = steps_of(&doc, "formula-checks")?;
    let verify = steps
        .iter()
        .find(|s| s["id"] == "verify")
        .ok_or("missing verify")?;
    assert_eq!(verify["env"]["GATED"], json!(""));
    assert_eq!(verify["env"]["GATED_CASKS"], json!("widget,widget-preview"));
    let run = verify["run"].as_str().ok_or("missing verify run")?;
    assert!(run.contains("--gated=\"$GATED\""), "{run}");
    assert!(run.contains("--gated-casks=\"$GATED_CASKS\""), "{run}");

    for cask in ["widget", "widget-preview"] {
        let style = steps
            .iter()
            .find(|s| s["name"] == format!("Style cask {cask}"))
            .ok_or("missing Style cask")?;
        let audit = steps
            .iter()
            .find(|s| s["name"] == format!("Audit cask {cask}"))
            .ok_or("missing Audit cask")?;
        let expected_if = format!("${{{{ steps.verify.outputs['cask-{cask}'] == 'changed' }}}}");
        assert_eq!(style["if"], expected_if);
        assert_eq!(audit["if"], expected_if);
        assert_eq!(style["run"], format!("brew style --cask \"$TAP/{cask}\""));
        assert_eq!(
            audit["run"],
            format!("brew audit --strict --cask \"$TAP/{cask}\"")
        );
        let key = format!("steps.verify.outputs.cask-{cask}");
        assert!(eval_bool(&expected_if, &[(&key, "changed")])?);
        assert!(!eval_bool(&expected_if, &[(&key, "")])?);
    }
    Ok(())
}

#[test]
fn shared_token_check_workflow_emits_distinct_formula_and_cask_gates() -> TestResult {
    let mut view = tap()?;
    view.files
        .insert(HOMEBREW_CONFIG_PATH, SHARED_TOKEN.as_bytes().to_vec());
    let files = expected_files(&view)?;
    let check_text = files
        .get(&HOMEBREW_CHECK_WORKFLOW_PATH)
        .ok_or("missing formula-check.yml")?;
    assert!(!check_text.contains("brew install --cask"), "{check_text}");
    let doc = document(check_text)?;
    let (refs, dangling) = dangling_refs(&doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    let steps = steps_of(&doc, "formula-checks")?;
    let verify = steps
        .iter()
        .find(|s| s["id"] == "verify")
        .ok_or("missing verify")?;
    assert_eq!(verify["env"]["GATED"], json!("widget"));
    assert_eq!(verify["env"]["GATED_CASKS"], json!("widget"));

    let f_style = steps
        .iter()
        .find(|s| s["name"] == "Style widget")
        .ok_or("missing Style widget")?;
    let c_style = steps
        .iter()
        .find(|s| s["name"] == "Style cask widget")
        .ok_or("missing Style cask widget")?;
    assert_eq!(
        f_style["if"],
        json!("${{ steps.verify.outputs['formula-widget'] == 'changed' }}")
    );
    assert_eq!(
        c_style["if"],
        json!("${{ steps.verify.outputs['cask-widget'] == 'changed' }}")
    );
    assert_eq!(c_style["run"], json!("brew style --cask \"$TAP/widget\""));

    let f_install = steps
        .iter()
        .find(|s| s["name"] == "Install widget")
        .ok_or("missing Install widget")?;
    assert_eq!(f_install["run"], json!("brew install --formula \"$TAP/widget\""));
    assert_eq!(f_install["if"], f_style["if"]);
    Ok(())
}

#[test]
fn cask_tap_preserves_taken_foreign_drift_and_helper_floor() -> TestResult {
    let mut view = load(&samples().join("homebrew-tap-cask"))?;
    relock(&mut view, TAP_HELPER.2 - 1)?;
    assert!(expected_files(&view).is_err());

    view.files
        .insert(HOMEBREW_CONFIG_PATH, CASK_ONLY.as_bytes().to_vec());
    relock(&mut view, TAP_HELPER.2)?;
    assert!(expected_files(&view).is_ok());

    let foreign = velnor_model::seal(
        "# Generated by velnor-gen. Foreign header.\n",
        "name: Foreign\n",
    );
    for path in [HOMEBREW_WORKFLOW_PATH, HOMEBREW_CHECK_WORKFLOW_PATH] {
        assert_eq!(
            expected_over(&view, &on_disk(&path, foreign.as_bytes())).err(),
            Some(taken(&path)),
            "{path}"
        );
        let (_, drifts) = plan_generate(&view, &on_disk(&path, b"name: mine\n"), false, &mut Vec::new())?;
        assert!(drifts.contains(&Drift::Foreign(path.clone())), "{path}");
    }
    let _: Value = json!({});
    Ok(())
}
