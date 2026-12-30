// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_gen::expected_files;
use velnor_model::PREVIEW_WORKFLOW_PATH;

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::release_fixture::{APP, RELEASE_HELPER_FLOOR};
use crate::release_preview_tap::{preview_tap_view, render_pair};
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::document;

fn assert_preview_cask_dispatches(
    preview_text: &str,
    preview_doc: &Value,
    expected_args: &[(&str, &str)],
    repo: &str,
) -> TestResult {
    assert_eq!(violations(preview_text)?, Vec::<String>::new());
    assert_eq!(secret_job_violations(preview_text)?, Vec::<String>::new());
    let (refs, dangling) = dangling_refs(preview_doc, &Callees::new());
    assert!(refs > 0 && dangling.is_empty(), "{dangling:#?}");

    let notify = &preview_doc["jobs"]["notify-tap"];
    assert_eq!(
        notify["timeout-minutes"],
        json!(10 + expected_args.len())
    );
    let steps = notify["steps"].as_array().ok_or("missing steps")?;
    let dispatches: Vec<&Value> = steps
        .iter()
        .filter(|s| {
            s["run"]
                .as_str()
                .is_some_and(|r| r.contains("homebrew dispatch"))
        })
        .collect();
    assert_eq!(dispatches.len(), expected_args.len());
    for (step, (flag, name)) in dispatches.iter().zip(expected_args) {
        assert_eq!(
            step["run"],
            json!(format!(
                "velnor-ci homebrew dispatch --tap={repo} {flag}={name} --tag=\"$TAG\""
            ))
        );
        assert_eq!(step["env"]["TAG"], json!("preview-${{ github.sha }}"));
    }
    Ok(())
}

#[test]
fn preview_workflow_dispatches_preview_casks_for_sample_and_mixed_tap() -> TestResult {
    let view = load(&samples().join("release-bin-tap-cask"))?;
    let preview_text = expected_files(&view)?
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("missing preview.yml")?;
    let preview_doc = document(&preview_text)?;
    assert_preview_cask_dispatches(
        &preview_text,
        &preview_doc,
        &[("--cask", "app-cask-preview")],
        "tailrocks/homebrew-tap",
    )?;

    let toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\nkeep = 5\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"app\"]\ncasks = [\"app-cask\"]\n";
    let mixed = preview_tap_view(&[APP], toml, RELEASE_HELPER_FLOOR)?;
    let (mixed_preview, mixed_doc, _, _) = render_pair(&mixed)?;
    assert_preview_cask_dispatches(
        &mixed_preview,
        &mixed_doc,
        &[
            ("--formula", "app-preview"),
            ("--cask", "app-cask-preview"),
        ],
        "acme/homebrew-tools",
    )
}
