// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_gen::expected_files;
use velnor_model::WORKFLOW_PATH;
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::golden::{load, samples, update_requested};

type TestResult = Result<(), Box<dyn Error>>;

fn rust_ci_workflow() -> Result<String, Box<dyn Error>> {
    let sample = samples().join("velnor-new");
    if update_requested(std::env::var_os("UPDATE_GOLDENS").as_deref()) {
        return Ok(expected_files(&load(&sample)?)?
            .remove(&WORKFLOW_PATH)
            .ok_or("no generated workflow")?);
    }
    Ok(fs::read_to_string(sample.join("expected").join(WORKFLOW_PATH.as_str()))?)
}

fn resolve(event: &'static str) -> impl Fn(&str) -> Result<Value, String> {
    move |path: &str| {
        Ok(Value::Str(match path {
            "github.event_name" => event.to_owned(),
            _ if path.ends_with(".outcome") => "success".to_owned(),
            _ if path.ends_with("rust_root_docs") => "run".to_owned(),
            _ if path.ends_with("rust_root_mode") => "some".to_owned(),
            _ if path.ends_with("rust_root_package_args") => "--workspace".to_owned(),
            _ => String::new(),
        }))
    }
}

#[test]
fn every_documentation_step_runs_on_a_pull_request() -> TestResult {
    let tree = crate::yaml_tree::document(&rust_ci_workflow()?)?;
    let mut checked = 0;
    for job in tree["jobs"].as_object().ok_or("no jobs")?.values() {
        for step in job["steps"].as_array().into_iter().flatten() {
            let name = step["name"].as_str().unwrap_or_default();
            if !name.starts_with("Documentation") {
                continue;
            }
            checked += 1;
            let condition = step["if"].as_str().ok_or("no if")?;
            let runs = evaluate(condition, &resolve("pull_request"))?.truthy();
            assert!(runs, "{name} on pull_request: {condition}");
        }
    }
    assert_ne!(
        checked, 0,
        "no Documentation step in the generated workflow"
    );
    Ok(())
}
