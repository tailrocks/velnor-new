// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

fn alone_steps(workflow: &Value) -> Vec<(String, String)> {
    let Some(jobs) = workflow.get("jobs").and_then(Value::as_object) else {
        return Vec::new();
    };
    jobs.values()
        .flat_map(|job| {
            job.get("steps")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .filter_map(|step| {
            let name = step.get("name")?.as_str()?;
            let package = name.strip_prefix("Check ")?.strip_suffix(" alone")?;
            let condition = step.get("if").and_then(Value::as_str).unwrap_or_default();
            Some((package.to_owned(), condition.to_owned()))
        })
        .collect()
}

#[test]
fn every_check_alone_step_of_this_repository_runs_on_a_pull_request() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workflow = document(&fs::read_to_string(root.join(".github/workflows/ci.yml"))?)?;
    let steps = alone_steps(&workflow);

    assert!(
        steps.iter().any(|(package, _)| package == "velnor-runner"),
        "ci.yml has no `Check velnor-runner alone` step: {steps:?}"
    );
    for (package, condition) in &steps {
        assert!(
            !condition.contains("github.event_name"),
            "step `Check {package} alone` is gated on the event, so a pull request skips it: {condition}"
        );
        assert!(
            condition.contains(&format!(" -p {package} ")),
            "step `Check {package} alone` lost its package selection: {condition}"
        );
    }
    Ok(())
}
