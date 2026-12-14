// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_gen::{GenerateError, expected_files};
use velnor_model::RELEASE_WORKFLOW_PATH;

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::release_family_fixture::{TOOLS_LIKE, family_view, generate};
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::document;

fn assert_dispatch_step(step: &Value, flag: &str, name: &str, repo: &str) {
    assert_eq!(
        step["if"],
        json!("${{ !cancelled() && steps.app.outcome == 'success' && steps.app.outputs.token != '' }}")
    );
    assert_eq!(
        step["env"]["GITHUB_TOKEN"],
        json!("${{ steps.app.outputs.token }}")
    );
    assert_eq!(
        step["run"],
        json!(format!(
            "velnor-ci homebrew dispatch --tap={repo} {flag}={name} --tag=\"$TAG\""
        ))
    );
}

fn dispatch_steps(doc: &Value) -> Result<Vec<&Value>, Box<dyn Error>> {
    let steps = doc["jobs"]["notify-tap"]["steps"]
        .as_array()
        .ok_or("missing notify-tap steps")?;
    Ok(steps
        .iter()
        .filter(|s| {
            s["run"]
                .as_str()
                .is_some_and(|r| r.contains("homebrew dispatch"))
        })
        .collect())
}

#[test]
fn cask_only_tap_sample_emits_tap_casks_only_and_cask_dispatch() -> TestResult {
    let view = load(&samples().join("release-bin-tap-cask"))?;
    let text = expected_files(&view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("missing release.yml")?;
    let doc = document(&text)?;
    let (refs, dangling) = dangling_refs(&doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    assert_eq!(doc["jobs"]["notify-tap"]["timeout-minutes"], json!(11));
    let dispatches = dispatch_steps(&doc)?;
    assert_eq!(dispatches.len(), 1);
    assert_dispatch_step(dispatches[0], "--cask", "app-cask", "tailrocks/homebrew-tap");

    let family_steps = doc["jobs"]["family"]["steps"]
        .as_array()
        .ok_or("missing family steps")?;
    let family_step = family_steps
        .iter()
        .find(|s| s["id"] == "family")
        .ok_or("missing family step")?;
    let run = family_step["run"].as_str().ok_or("missing family run")?;
    assert!(run.contains("--require-stable-version --tap-casks-only"), "{run}");
    assert!(family_step["env"]["VELNOR_TAP_LINUX_X64_ASSETS"].is_null());
    Ok(())
}

#[test]
fn mixed_formulas_and_casks_tap_dispatches_both_and_enforces_key_gate() -> TestResult {
    let config = format!(
        "family_trigger = \"tag_push\"\nattest = true\n{TOOLS_LIKE}[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"app\", \"tools\"]\ncasks = [\"app-cask\"]\n"
    );
    let below = family_view("0.1.131", &config, false)?;
    assert!(matches!(
        expected_files(&below),
        Err(GenerateError::ConfigKeyHelperTooOld { file, .. })
            if file == ".velnor/release.toml"
    ));

    let (text, _) = generate("0.1.132", &config)?;
    let doc = document(&text)?;
    let (refs, dangling) = dangling_refs(&doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    assert_eq!(doc["jobs"]["notify-tap"]["timeout-minutes"], json!(13));
    let dispatches = dispatch_steps(&doc)?;
    assert_eq!(dispatches.len(), 3);
    assert_dispatch_step(dispatches[0], "--formula", "app", "acme/homebrew-tools");
    assert_dispatch_step(dispatches[1], "--formula", "tools", "acme/homebrew-tools");
    assert_dispatch_step(dispatches[2], "--cask", "app-cask", "acme/homebrew-tools");

    let family_steps = doc["jobs"]["family"]["steps"]
        .as_array()
        .ok_or("missing family steps")?;
    let family_step = family_steps
        .iter()
        .find(|s| s["id"] == "family")
        .ok_or("missing family step")?;
    let run = family_step["run"].as_str().ok_or("missing family run")?;
    assert!(run.contains("--require-stable-version"), "{run}");
    assert!(!run.contains("--tap-casks-only"), "{run}");
    assert!(family_step["env"]["VELNOR_TAP_LINUX_X64_ASSETS"].is_string());
    Ok(())
}
