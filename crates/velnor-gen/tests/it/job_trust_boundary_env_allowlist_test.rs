// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::golden::{sample_dirs, samples};
use crate::job_trust_boundary_env_keys::{JOB_ENV, STEP_ENV, WORKFLOW_ENV};

use crate::io::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_context::unsafe_execution_context;
use crate::job_trust_boundary_equality::load;
use crate::job_trust_boundary_exceptions::{Guard, entries, guard};

// Variables git, the dynamic loader, bash and cargo read before any generated
// command runs. None is a name the generator emits; RUSTC_WRAPPER is, but only
// as the empty string.
const ENVIRONMENT: [(&str, &str); 8] = [
    ("GIT_CONFIG_COUNT", "1"),
    ("GIT_CONFIG_KEY_0", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_0", "./scripts/x.sh"),
    ("GIT_CONFIG_GLOBAL", "./.gitconfig"),
    ("HOME", "${{ github.workspace }}"),
    ("LD_LIBRARY_PATH", "./lib"),
    ("BASH_FUNC_git%%", "() { ./x; }"),
    ("RUSTC_WRAPPER", "./scripts/wrap.sh"),
];

fn workflow_with(level: &str, name: &str, value: &str) -> Value {
    let plan = json!({"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"});
    let publish = json!({"name": "publish", "env": {"GH_TOKEN": "${{ github.token }}"}, "run": "true"});
    let mut workflow = json!({"jobs": {"j": {"steps": [plan, publish]}}});
    match level {
        "workflow" => workflow["env"][name] = json!(value),
        "job" => workflow["jobs"]["j"]["env"][name] = json!(value),
        _ => workflow["jobs"]["j"]["steps"][0]["env"][name] = json!(value),
    }
    workflow
}

#[test]
fn a_generated_helper_step_with_no_extra_env_is_safe() -> TestResult {
    let workflow = json!({"jobs": {"j": {"steps": [
        {"name": "helper", "run": ". \"$VELNOR_EXEC\" plan"},
        {"name": "publish", "env": {"GH_TOKEN": "${{ github.token }}"}, "run": "true"}]}}});
    assert_eq!(violations(&workflow.to_string())?, Vec::<String>::new());
    Ok(())
}

#[test]
fn any_env_name_the_generator_does_not_emit_makes_a_step_repository_code() -> TestResult {
    for (name, value) in ENVIRONMENT {
        for level in ["workflow", "job", "step"] {
            let workflow = workflow_with(level, name, value);
            let step = &workflow["jobs"]["j"]["steps"][0];
            let job = &workflow["jobs"]["j"];
            assert!(unsafe_execution_context(step, job, &workflow), "{name} at the {level} level");
            let found = violations(&workflow.to_string())?;
            assert_eq!(found, vec!["j: \"publish\" carries a token".to_owned()], "{name} at the {level} level");
        }
    }
    Ok(())
}

#[test]
fn the_tools_save_exception_refuses_any_env_name_the_generator_does_not_emit() -> TestResult {
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::ToolsSave)) {
        let (workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
        for (name, value) in ENVIRONMENT {
            let mut at_job = workflow.clone();
            at_job["jobs"][entry.job]["env"][name] = json!(value);
            assert!(!guard(&at_job, entry, &dir), "{}: {name} at job", entry.workflow);
            let mut at_workflow = workflow.clone();
            at_workflow["env"][name] = json!(value);
            assert!(!guard(&at_workflow, entry, &dir), "{}: {name} at workflow", entry.workflow);
        }
    }
    Ok(())
}

fn names(env: &Value, into: &mut BTreeSet<String>) {
    if let Some(map) = env.as_object() {
        into.extend(map.keys().cloned());
    }
}

#[test]
fn the_env_allowlists_equal_the_names_the_generator_emits() -> TestResult {
    let [mut workflow_names, mut job_names, mut step_names] = <[BTreeSet<String>; 3]>::default();
    for sample in sample_dirs(&samples())? {
        let Ok(files) = fs::read_dir(sample.join("expected/.github/workflows")) else {
            continue;
        };
        for file in files {
            let workflow = crate::yaml_tree::document(&fs::read_to_string(file?.path())?)?;
            names(&workflow["env"], &mut workflow_names);
            for job in workflow["jobs"].as_object().ok_or("jobs")?.values() {
                names(&job["env"], &mut job_names);
                for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
                    names(&step["env"], &mut step_names);
                }
            }
        }
    }
    let listed = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<BTreeSet<_>>();
    assert_eq!(listed(WORKFLOW_ENV), workflow_names, "workflow env");
    assert_eq!(listed(JOB_ENV), job_names, "job env");
    assert_eq!(listed(STEP_ENV), step_names, "step env");
    Ok(())
}
