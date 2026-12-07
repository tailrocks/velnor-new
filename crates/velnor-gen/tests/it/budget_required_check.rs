// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::Value as Json;

use crate::budget::budgeted;
use crate::facts::TestResult;
use crate::pipeline::workflow;

const VARIABLE: &str = "VELNOR_REQUIRED_CHECK";
const BUDGET: &str = "[budget]\nmain_wall_seconds = 600\n";
const GATE: &str = "required_check = \"Gate\"\n";

fn budget_job(version: &str, required_check: &str) -> Result<Json, Box<dyn Error>> {
    let files = budgeted(version, &format!("{required_check}{BUDGET}"))?;
    let tree = crate::yaml_tree::document(&workflow(&files)?)?;
    Ok(tree
        .pointer("/jobs/rust-budget")
        .ok_or("the budget job is missing")?
        .clone())
}

fn steps(job: &Json) -> impl Iterator<Item = &Json> {
    job.get("steps").and_then(Json::as_array).into_iter().flatten()
}

fn env_of(holder: &Json) -> BTreeMap<String, String> {
    holder
        .get("env")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_owned()))
        .collect()
}

fn budget_step_env(job: &Json) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
    let step = steps(job)
        .find(|step| {
            step.get("name")
                .and_then(Json::as_str)
                .is_some_and(|name| name.contains("Check the speed budget"))
        })
        .ok_or("the budget step is missing")?;
    Ok(env_of(step))
}

fn holders_of_the_variable(job: &Json) -> Vec<String> {
    steps(job)
        .chain(std::iter::once(job))
        .filter(|holder| env_of(holder).contains_key(VARIABLE))
        .map(|holder| {
            holder
                .get("run")
                .and_then(Json::as_str)
                .unwrap_or("the job")
                .to_owned()
        })
        .collect()
}

fn keys(env: &BTreeMap<String, String>) -> Vec<&str> {
    env.keys().map(String::as_str).collect()
}

#[test]
fn a_helper_that_reads_the_required_check_is_told_it_by_the_budget_step() -> TestResult {
    for (version, config, expected) in [
        ("0.1.125", GATE, "Gate"),
        ("0.1.126", GATE, "Gate"),
        ("0.1.124", GATE, "Required"),
        ("0.1.125", "", "Required"),
    ] {
        let job = budget_job(version, config)?;
        let env = budget_step_env(&job)?;
        assert_eq!(
            keys(&env),
            ["GITHUB_TOKEN", "VELNOR_BUDGET_SELECTION", VARIABLE],
            "the env of the budget step at {version} with {config:?}: {env:?}"
        );
        assert_eq!(
            env.get(VARIABLE).map(String::as_str),
            Some(expected),
            "the required check the budget step is told at {version} with {config:?}: {env:?}"
        );
        assert_eq!(
            holders_of_the_variable(&job),
            [". \"$VELNOR_EXEC\" bench budget --last 10"],
            "only the budget step names the required check at {version} with {config:?}"
        );
    }
    Ok(())
}

#[test]
fn a_helper_below_the_gate_gets_the_budget_step_it_always_got() -> TestResult {
    for version in ["0.1.124", "0.1.116"] {
        let job = budget_job(version, GATE)?;
        let env = budget_step_env(&job)?;
        assert_eq!(
            keys(&env),
            ["GITHUB_TOKEN", "VELNOR_BUDGET_SELECTION"],
            "the env of the budget step at {version} with a custom required check: {env:?}"
        );
        assert_eq!(
            holders_of_the_variable(&job),
            Vec::<String>::new(),
            "nothing in the budget job names the required check at {version}"
        );
    }
    Ok(())
}
