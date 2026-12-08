// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use serde_json::{Value, json};

use crate::golden::samples;
use crate::io::TestResult;
use crate::job_trust_boundary_exceptions::{Guard, entries, guard};

#[test]
fn image_exception_rejects_case_insensitive_forbidden_inputs() -> TestResult {
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::ImagePublish)) {
        let (sample, file) = entry.workflow.split_once('/').ok_or("workflow")?;
        let workflows = samples().join(sample).join("expected/.github/workflows");
        let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert!(guard(&workflow, entry, &workflows), "{}", entry.workflow);
        for input in [
            "Secrets",
            "SECRET-FILES",
            "Secret-Envs",
            "BUILD-CONTEXTS",
            "BUILD-ARGS",
        ] {
            let mut changed = workflow.clone();
            let steps = changed["jobs"][entry.job]["steps"]
                .as_array_mut()
                .ok_or("steps")?;
            let step = steps
                .iter_mut()
                .find(|step| step["name"] == entry.step)
                .ok_or("step")?;
            step["with"][input] = json!("attacker");
            assert!(
                !guard(&changed, entry, &workflows),
                "{}: {input}",
                entry.workflow
            );
        }
    }
    Ok(())
}

#[test]
fn ruleset_exception_rejects_working_directory_overrides() -> TestResult {
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::Ruleset)) {
        let (sample, file) = entry.workflow.split_once('/').ok_or("workflow")?;
        let workflows = samples().join(sample).join("expected/.github/workflows");
        let workflow: Value =
            crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert!(guard(&workflow, entry, &workflows), "{}", entry.workflow);
        for level in ["step", "job", "workflow"] {
            let mut changed = workflow.clone();
            match level {
                "step" => {
                    let steps = changed["jobs"][entry.job]["steps"]
                        .as_array_mut()
                        .ok_or("steps")?;
                    let step = steps
                        .iter_mut()
                        .find(|step| step["name"] == entry.step)
                        .ok_or("step")?;
                    step["working-directory"] = json!("attacker");
                }
                "job" => {
                    changed["jobs"][entry.job]["defaults"]["run"]["working-directory"] =
                        json!("attacker");
                }
                "workflow" => changed["defaults"]["run"]["working-directory"] = json!("attacker"),
                _ => unreachable!(),
            }
            assert!(
                !guard(&changed, entry, &workflows),
                "{}: {level}",
                entry.workflow
            );
        }
    }
    Ok(())
}
