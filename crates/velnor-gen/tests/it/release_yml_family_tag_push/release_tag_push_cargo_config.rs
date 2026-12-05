// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use serde_json::Value;
use velnor_model::RELEASE_WORKFLOW_PATH;

use super::tag_push_with_private_sources;
use crate::golden::{sample_dirs, samples};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

const SECRET: &str = "${{ secrets.";
const CHECKOUT: &str = "actions/checkout";
const MISE_ACTION: &str = "jdx/mise-action";

fn jobs(workflow: &Value) -> Result<&serde_json::Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

fn uses(step: &Value, action: &str) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|used| used.starts_with(action))
}

fn holds_secret(step: &Value) -> bool {
    step.to_string().contains(SECRET)
}

fn can_write(workflow: &Value, job: &Value) -> bool {
    let permissions = if job.get("permissions").is_some() {
        &job["permissions"]
    } else {
        &workflow["permissions"]
    };
    match permissions {
        Value::Object(map) => map
            .values()
            .any(|access| !matches!(access.as_str(), Some("read" | "none"))),
        Value::String(access) => access != "read-all",
        _ => false,
    }
}

fn holds_authority(workflow: &Value, job: &Value) -> bool {
    can_write(workflow, job) || steps(job).iter().any(holds_secret)
}

fn runs_release_plz(workflow: &Value) -> bool {
    ["release-pr", "tag"]
        .iter()
        .any(|id| workflow["jobs"].get(*id).is_some())
}

fn violations(workflow: &Value, skip_builds: bool) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for (id, job) in jobs(workflow)? {
        if (skip_builds && id.starts_with("build-")) || !holds_authority(workflow, job) {
            continue;
        }
        for step in steps(job) {
            if uses(step, CHECKOUT) || uses(step, MISE_ACTION) {
                found.push(format!("{id}: {}", step["uses"]));
            }
        }
    }
    Ok(found)
}

#[test]
fn no_job_that_holds_a_secret_or_write_permission_checks_out_or_installs_tools() -> TestResult {
    let mut checked = 0;
    let mut holders = 0;
    for sample in sample_dirs(&samples())? {
        let path = sample
            .join("expected")
            .join(RELEASE_WORKFLOW_PATH.as_str());
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let workflow = document(&text)?;
        if runs_release_plz(&workflow) {
            continue;
        }
        checked += 1;
        holders += jobs(&workflow)?
            .values()
            .filter(|job| holds_authority(&workflow, job))
            .count();
        assert_eq!(violations(&workflow, false)?, Vec::<String>::new(), "{path:?}");
    }
    assert!(checked >= 2 && holders >= checked);
    Ok(())
}

#[test]
fn a_private_sources_build_job_takes_its_token_after_checkout_and_before_any_repository_code() -> TestResult {
    let files = tag_push_with_private_sources("0.1.124", true)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    let workflow = document(text)?;
    assert_eq!(violations(&workflow, true)?, Vec::<String>::new());
    let mut builds = 0;
    for (id, job) in jobs(&workflow)? {
        if !id.starts_with("build-") {
            continue;
        }
        builds += 1;
        let steps = steps(job);
        let token = steps
            .iter()
            .position(holds_secret)
            .ok_or_else(|| format!("{id}: no step holds the private token"))?;
        let checkout = steps
            .iter()
            .position(|step| uses(step, CHECKOUT))
            .ok_or_else(|| format!("{id}: no checkout"))?;
        let code = steps
            .iter()
            .position(|step| {
                uses(step, MISE_ACTION)
                    || step["run"]
                        .as_str()
                        .is_some_and(|run| run.split_whitespace().any(|word| word == "cargo"))
            })
            .ok_or_else(|| format!("{id}: no repository code runs"))?;
        let last_secret = steps
            .iter()
            .rposition(holds_secret)
            .ok_or("no secret step")?;
        assert!(
            checkout < token && last_secret < code,
            "{id}: checkout {checkout}, token {token}, last secret {last_secret}, repository code {code}"
        );
    }
    assert!(builds > 0);
    Ok(())
}
