// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::TestResult;
use crate::job_trust_boundary::{exception_differences, violations};
use crate::job_trust_boundary_exception_guards::image_publish_guard;
use crate::job_trust_boundary_exceptions::{Exception, Guard, entries, guard};

fn exception_step_mut<'a>(
    workflow: &'a mut Value,
    entry: &Exception,
) -> Result<&'a mut Value, Box<dyn std::error::Error>> {
    let steps = workflow["jobs"][entry.job]["steps"]
        .as_array_mut()
        .ok_or("steps")?;
    steps
        .iter_mut()
        .find(|step| step["name"] == entry.step)
        .ok_or_else(|| "step".into())
}

#[test]
fn image_publish_rejects_token_build_arguments() -> TestResult {
    let path = samples().join("image-ghcr/expected/.github/workflows/image.yml");
    let mut workflow = crate::yaml_tree::document(&fs::read_to_string(path)?)?;
    let steps = workflow["jobs"]["image-cluster-svc-publish"]["steps"]
        .as_array_mut()
        .ok_or("steps")?;
    let step = steps
        .iter_mut()
        .find(|step| step["name"] == "Build and push the cluster-svc image")
        .ok_or("step")?;
    assert!(image_publish_guard(step));
    for argument in [
        "TOKEN=${{ github['token'] }}",
        "TOKEN=${{ steps.mint.outputs.token }}",
        "TOKEN=${{ env.SOME_TOKEN }}",
        "FEATURE=unexpected",
    ] {
        step["with"]["build-args"] = json!(argument);
        assert!(!image_publish_guard(step), "{argument}");
    }
    Ok(())
}

#[test]
fn ruleset_and_tools_save_exceptions_require_the_original_operation() -> TestResult {
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::Ruleset | Guard::ToolsSave))
    {
        let (sample, file) = entry.workflow.split_once('/').ok_or("workflow")?;
        let workflows = samples().join(sample).join("expected/.github/workflows");
        let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert!(guard(&workflow, entry, &workflows), "{}", entry.workflow);
        let mut changed = workflow.clone();
        exception_step_mut(&mut changed, entry)?["run"] = if matches!(entry.guard, Guard::Ruleset) {
            json!("node scripts/attacker.mjs")
        } else {
            json!(". \"$VELNOR_EXEC\" cache check --success false")
        };
        assert!(!guard(&changed, entry, &workflows), "{}", entry.workflow);
        let mut changed = workflow.clone();
        if matches!(entry.guard, Guard::Ruleset) {
            changed["jobs"][entry.job]["if"] = json!("${{ always() }}");
        } else {
            exception_step_mut(&mut changed, entry)?["if"] = json!("${{ always() }}");
        }
        assert!(
            !guard(&changed, entry, &workflows),
            "{}: condition",
            entry.workflow
        );
        if matches!(entry.guard, Guard::Ruleset) {
            let mut changed = workflow.clone();
            exception_step_mut(&mut changed, entry)?["if"] = json!("${{ always() }}");
            assert!(
                !guard(&changed, entry, &workflows),
                "{}: step condition",
                entry.workflow
            );
            let mut changed = workflow.clone();
            exception_step_mut(&mut changed, entry)?["env"]["NODE_OPTIONS"] =
                json!("--require ./scripts/preload.js");
            assert!(
                !guard(&changed, entry, &workflows),
                "{}: node preload",
                entry.workflow
            );
            for level in ["workflow", "job"] {
                let mut changed = workflow.clone();
                let env = if level == "workflow" {
                    &mut changed["env"]
                } else {
                    &mut changed["jobs"][entry.job]["env"]
                };
                env["NODE_OPTIONS"] = json!("--require ./scripts/preload.js");
                assert!(
                    !guard(&changed, entry, &workflows),
                    "{}: {level} node preload",
                    entry.workflow
                );
            }
        }
        let mut changed = workflow.clone();
        exception_step_mut(&mut changed, entry)?["shell"] = json!("./scripts/shell {0}");
        assert!(
            !guard(&changed, entry, &workflows),
            "{}: shell",
            entry.workflow
        );
        if matches!(entry.guard, Guard::ToolsSave) {
            let mut changed = workflow.clone();
            exception_step_mut(&mut changed, entry)?["env"]["CACHE_OK"] = json!("true");
            assert!(
                !guard(&changed, entry, &workflows),
                "{}: cache result",
                entry.workflow
            );
        }
    }
    Ok(())
}

#[test]
fn listed_violation_that_disappears_is_stale() -> TestResult {
    let original = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: publish\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: 'true'\n";
    let listed: BTreeSet<_> = ["j: \"publish\" carries a token".to_owned()].into();
    let found: BTreeSet<_> = violations(original)?.into_iter().collect();
    assert_eq!(
        exception_differences(&found, &listed, &listed),
        (vec![], vec![])
    );
    let changed = original.replace("run: cargo build", "run: 'true'");
    let found: BTreeSet<_> = violations(&changed)?.into_iter().collect();
    assert_eq!(
        exception_differences(&found, &listed, &listed).1,
        vec![listed.first().ok_or("entry")?]
    );
    Ok(())
}
