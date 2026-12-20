// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;

use serde_json::{Value, json};
use velnor_gen::{Drift, expected_files, expected_over, plan_generate};
use velnor_model::helper_gates::TAP_HELPER;
use velnor_model::{HOMEBREW_CHECK_WORKFLOW_PATH, HOMEBREW_CONFIG_PATH, HOMEBREW_WORKFLOW_PATH};

use super::checks::{
    TestResult, assert_permissions_and_environments, assert_token_and_secret_placement, steps_of,
};
use super::wiring::{
    assert_artifact_handoff_and_steps, assert_concurrency_and_expressions, eval_bool,
};
use super::{check_workflow, on_disk, relock, render_check_sample, render_sample, taken, tap};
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

fn step_with_pos<'a>(steps: &'a [Value], name: &str) -> Result<(usize, &'a Value), Box<dyn Error>> {
    steps
        .iter()
        .enumerate()
        .find(|(_, step)| step["name"].as_str() == Some(name))
        .ok_or_else(|| format!("missing step {name:?}").into())
}

fn assert_cask_gates(steps: &[Value], casks: &[(&str, &str, &[&str])]) -> TestResult {
    let (detect_idx, _) = step_with_pos(steps, "Check the detected versions")?;
    let tail = &steps[detect_idx + 1..];
    let total_expected: usize = casks.iter().map(|(_, _, peers)| 3 + peers.len()).sum();
    assert_eq!(tail.len(), total_expected);
    let mut cursor = 0;
    for (name, os, peers) in casks {
        let len = 3 + peers.len();
        let group = &tail[cursor..cursor + len];
        cursor += len;
        let expected_if = format!("${{{{ steps.verify.outputs['cask-{name}'] == 'changed' }}}}");
        let expected_env = json!({
            "HOMEBREW_NO_AUTO_UPDATE": "1",
            "HOMEBREW_NO_ANALYTICS": "1",
            "TAP": "${{ steps.verify.outputs.tap }}",
        });
        let mut expected_steps = vec![(
            format!("Trust cask {name}"),
            format!("brew trust --cask \"$TAP/{name}\""),
        )];
        for peer in *peers {
            expected_steps.push((
                format!("Trust cask {peer} for {name}"),
                format!("brew trust --cask \"$TAP/{peer}\""),
            ));
        }
        expected_steps.extend([
            (
                format!("Style cask {name}"),
                format!("brew style --cask \"$TAP/{name}\""),
            ),
            (
                format!("Audit cask {name}"),
                format!("brew audit --strict --cask --os={os} \"$TAP/{name}\""),
            ),
        ]);
        for (step, (step_name, command)) in group.iter().zip(expected_steps) {
            assert_eq!(step["name"], step_name);
            assert_eq!(step["if"], expected_if);
            assert_eq!(step["env"], expected_env);
            assert_eq!(step["run"], command);
            assert!(command.contains("--cask"), "{command}");
        }
    }
    Ok(())
}

#[test]
fn cask_only_check_workflow_emits_only_linux_safe_cask_gates() -> TestResult {
    let (text, doc) = render_check_sample("homebrew-tap-cask")?;
    assert!(!text.contains("brew install --cask"), "{text}");
    assert!(!text.contains("brew trust --formula"), "{text}");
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

    assert_cask_gates(
        steps,
        &[
            ("widget", "ventura", &["widget-preview"][..]),
            ("widget-preview", "golden_gate", &["widget"][..]),
        ],
    )?;

    for cask in ["widget", "widget-preview"] {
        let (_, trust) = step_with_pos(steps, &format!("Trust cask {cask}"))?;
        let cond = trust["if"].as_str().ok_or("missing if")?;
        let key = format!("steps.verify.outputs.cask-{cask}");
        assert!(eval_bool(cond, &[(&key, "changed")])?);
        assert!(!eval_bool(cond, &[(&key, "")])?);
    }
    Ok(())
}

#[test]
fn cask_trust_covers_the_conflict_component() -> TestResult {
    let mut view = load(&samples().join("homebrew-tap-cask"))?;
    let mut cfg = String::from("schema = 1\nbot_app = \"acme-tap-bot\"\n");
    for (name, conflicts, target) in [
        ("alpha", "\"beta\"", "11.0"),
        ("beta", "\"alpha\", \"gamma\"", "11.0"),
        ("gamma", "\"beta\"", "11.0"),
        ("delta", "", "15.0"),
    ] {
        let _ = write!(
            cfg,
            "\n[[cask]]\nname = \"{name}\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\napp = \"Widget.app\"\nconflicts_with = [{conflicts}]\nmacos_deployment_target = \"{target}\"\ndesc = \"Widget\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"{name}-{{{{ version }}}}.zip\"\n"
        );
    }
    view.files.insert(HOMEBREW_CONFIG_PATH, cfg.into_bytes());
    let text = check_workflow(&view)?;
    let doc = document(&text)?;
    let steps = steps_of(&doc, "formula-checks")?;
    assert_cask_gates(
        steps,
        &[
            ("alpha", "golden_gate", &["beta", "gamma"]),
            ("beta", "golden_gate", &["alpha", "gamma"]),
            ("gamma", "golden_gate", &["alpha", "beta"]),
            ("delta", "sequoia", &[]),
        ],
    )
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
    let (_, verify) = step_with_pos(steps, "Verify the formulas")?;
    assert_eq!(verify["env"]["GATED"], json!("widget"));
    assert_eq!(verify["env"]["GATED_CASKS"], json!("widget"));

    let (f_trust_idx, f_trust) = step_with_pos(steps, "Trust widget")?;
    let (f_style_idx, f_style) = step_with_pos(steps, "Style widget")?;
    let (c_trust_idx, c_trust) = step_with_pos(steps, "Trust cask widget")?;
    let (c_style_idx, c_style) = step_with_pos(steps, "Style cask widget")?;
    assert!(f_trust_idx < f_style_idx);
    assert!(c_trust_idx < c_style_idx);
    assert_eq!(
        f_trust["run"],
        json!("brew trust --formula \"$TAP/widget\"")
    );
    assert_eq!(c_trust["run"], json!("brew trust --cask \"$TAP/widget\""));
    let f_if = f_trust["if"].as_str().ok_or("missing formula if")?;
    let c_if = c_trust["if"].as_str().ok_or("missing cask if")?;
    assert_eq!(f_style["if"], f_if);
    assert_eq!(c_style["if"], c_if);
    assert_eq!(c_style["run"], json!("brew style --cask \"$TAP/widget\""));

    let f_only = [
        ("steps.verify.outputs.formula-widget", "changed"),
        ("steps.verify.outputs.cask-widget", ""),
    ];
    let c_only = [
        ("steps.verify.outputs.formula-widget", ""),
        ("steps.verify.outputs.cask-widget", "changed"),
    ];
    assert!(eval_bool(f_if, &f_only)? && !eval_bool(c_if, &f_only)?);
    assert!(eval_bool(c_if, &c_only)? && !eval_bool(f_if, &c_only)?);

    let (_, f_install) = step_with_pos(steps, "Install widget")?;
    assert_eq!(
        f_install["run"],
        json!("brew install --formula \"$TAP/widget\"")
    );
    assert_eq!(f_install["if"], f_style["if"]);
    Ok(())
}

#[test]
fn cask_tap_preserves_taken_foreign_drift_and_helper_floor() -> TestResult {
    let mut view = load(&samples().join("homebrew-tap-cask"))?;
    relock(&mut view, TAP_HELPER.patch() - 1)?;
    assert!(expected_files(&view).is_err());

    view.files
        .insert(HOMEBREW_CONFIG_PATH, CASK_ONLY.as_bytes().to_vec());
    relock(&mut view, TAP_HELPER.patch())?;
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
        let (_, drifts) = plan_generate(
            &view,
            &on_disk(&path, b"name: mine\n"),
            false,
            &mut Vec::new(),
        )?;
        assert!(drifts.contains(&Drift::Foreign(path.clone())), "{path}");
    }
    let _: Value = json!({});
    Ok(())
}
