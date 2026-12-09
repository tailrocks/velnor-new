// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::golden::{sample_dirs, samples};
use crate::job_trust_boundary_env_keys::{ENV_PAIRS_PATH, EnvPairs, allowed_pairs};

use crate::io::TestResult;
use crate::job_trust_boundary::violations;
use crate::job_trust_boundary_context::unsafe_execution_context;
use crate::job_trust_boundary_equality::load;
use crate::job_trust_boundary_exceptions::{Guard, entries, guard};

const LEVELS: [&str; 3] = ["workflow", "job", "step"];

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

fn refuses_at_every_level(name: &str, value: &str) -> TestResult {
    let emitted = emitted_pairs()?;
    for level in LEVELS {
        if emitted.contains(&(level.to_owned(), name.to_owned(), value.to_owned())) {
            let workflow = workflow_with(level, name, value);
            let step = &workflow["jobs"]["j"]["steps"][0];
            let job = &workflow["jobs"]["j"];
            assert!(!unsafe_execution_context(step, job, &workflow), "{name}={value} is emitted at the {level} level");
            continue;
        }
        let workflow = workflow_with(level, name, value);
        let step = &workflow["jobs"]["j"]["steps"][0];
        let job = &workflow["jobs"]["j"];
        assert!(unsafe_execution_context(step, job, &workflow), "{name}={value} at the {level} level");
        let found = violations(&workflow.to_string())?;
        assert_eq!(found, vec!["j: \"publish\" carries a token".to_owned()], "{name}={value} at the {level} level");
    }
    Ok(())
}

fn tools_save_refuses(name: &str, value: &str) -> TestResult {
    let mut checked = 0;
    for entry in entries().filter(|entry| matches!(entry.guard, Guard::ToolsSave)) {
        let (workflow, dir) = load(entry)?;
        assert!(guard(&workflow, entry, &dir), "{}: control", entry.workflow);
        let mut at_job = workflow.clone();
        at_job["jobs"][entry.job]["env"][name] = json!(value);
        assert!(!guard(&at_job, entry, &dir), "{}: {name}={value} at job", entry.workflow);
        let mut at_workflow = workflow.clone();
        at_workflow["env"][name] = json!(value);
        assert!(!guard(&at_workflow, entry, &dir), "{}: {name}={value} at workflow", entry.workflow);
        checked += 1;
    }
    assert_eq!(checked, 5);
    Ok(())
}

macro_rules! vector {
    ($refuses:ident, $tools:ident, $name:literal, $value:literal) => {
        #[test]
        fn $refuses() -> TestResult {
            refuses_at_every_level($name, $value)
        }

        #[test]
        fn $tools() -> TestResult {
            tools_save_refuses($name, $value)
        }
    };
}

vector!(rustup_toolchain_refuses, rustup_toolchain_refuses_tools_save, "RUSTUP_TOOLCHAIN", "${{ github.workspace }}/tc");
vector!(mise_global_config_refuses, mise_global_config_refuses_tools_save, "MISE_GLOBAL_CONFIG_FILE", "${{ github.workspace }}/evil.toml");
vector!(mise_system_config_refuses, mise_system_config_refuses_tools_save, "MISE_SYSTEM_CONFIG_FILE", "${{ github.workspace }}/evil.toml");
vector!(mise_trusted_paths_refuses, mise_trusted_paths_refuses_tools_save, "MISE_TRUSTED_CONFIG_PATHS", "${{ github.workspace }}");
vector!(mise_no_config_false_refuses, mise_no_config_false_refuses_tools_save, "MISE_NO_CONFIG", "false");
vector!(cargo_home_refuses, cargo_home_refuses_tools_save, "CARGO_HOME", "${{ github.workspace }}/cargo");
vector!(rustup_home_refuses, rustup_home_refuses_tools_save, "RUSTUP_HOME", "${{ github.workspace }}/rustup");
vector!(mise_rustup_home_refuses, mise_rustup_home_refuses_tools_save, "MISE_RUSTUP_HOME", "${{ github.workspace }}/rustup");
vector!(mise_cargo_home_refuses, mise_cargo_home_refuses_tools_save, "MISE_CARGO_HOME", "${{ github.workspace }}/cargo");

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
        refuses_at_every_level(name, value)?;
    }
    Ok(())
}

#[test]
fn the_tools_save_exception_refuses_any_env_name_the_generator_does_not_emit() -> TestResult {
    for (name, value) in ENVIRONMENT {
        tools_save_refuses(name, value)?;
    }
    Ok(())
}

pub(crate) fn emitted_pairs() -> Result<EnvPairs, Box<dyn std::error::Error>> {
    let mut pairs = BTreeSet::new();
    let mut collect = |level: &str, env: &Value| {
        for (name, value) in env.as_object().into_iter().flatten() {
            pairs.insert((level.to_owned(), name.clone(), value.as_str().unwrap_or_default().to_owned()));
        }
    };
    for sample in sample_dirs(&samples())? {
        let Ok(files) = fs::read_dir(sample.join("expected/.github/workflows")) else {
            continue;
        };
        for file in files {
            let workflow = crate::yaml_tree::document(&fs::read_to_string(file?.path())?)?;
            collect("workflow", &workflow["env"]);
            for job in workflow["jobs"].as_object().ok_or("jobs")?.values() {
                collect("job", &job["env"]);
                for step in job["steps"].as_array().map_or(&[][..], Vec::as_slice) {
                    collect("step", &step["env"]);
                }
            }
        }
    }
    Ok(pairs)
}

#[test]
fn an_emitted_name_with_any_other_value_makes_a_step_repository_code() -> TestResult {
    let emitted = emitted_pairs()?;
    let names = emitted.iter().map(|(level, name, _)| (level.as_str(), name.as_str())).collect::<BTreeSet<_>>();
    for (level, name) in names {
        let value = "./evil";
            let workflow = workflow_with(level, name, value);
            let step = &workflow["jobs"]["j"]["steps"][0];
            let job = &workflow["jobs"]["j"];
            assert!(unsafe_execution_context(step, job, &workflow), "{name} at the {level} level");
    }
    Ok(())
}

#[test]
fn the_env_allowlist_equals_the_pairs_the_generator_emits() -> TestResult {
    let emitted = emitted_pairs()?;
    if crate::golden::update_requested(std::env::var_os("UPDATE_TRUST_SNAPSHOTS").as_deref()) {
        let pairs = emitted.iter().collect::<Vec<_>>();
        fs::write(ENV_PAIRS_PATH, format!("{}\n", serde_json::to_string_pretty(&pairs)?))?;
        return Ok(());
    }
    assert_eq!(allowed_pairs(), &emitted, "run `UPDATE_TRUST_SNAPSHOTS=1 cargo nextest run` and review {ENV_PAIRS_PATH}");
    Ok(())
}

#[test]
fn an_env_that_is_not_a_map_makes_a_step_repository_code() {
    for env in [json!("${{ fromJSON(inputs.env) }}"), json!([{"A": "1"}]), json!(1)] {
        for level in LEVELS {
            let mut workflow = workflow_with(level, "UNUSED", "1");
            match level {
                "workflow" => workflow["env"] = env.clone(),
                "job" => workflow["jobs"]["j"]["env"] = env.clone(),
                _ => workflow["jobs"]["j"]["steps"][0]["env"] = env.clone(),
            }
            let step = &workflow["jobs"]["j"]["steps"][0];
            let job = &workflow["jobs"]["j"];
            assert!(unsafe_execution_context(step, job, &workflow), "{env} at the {level} level");
        }
    }
}
