// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::RELEASE_WORKFLOW_PATH;

use super::tag_push_with_private_sources;
use crate::yaml_tree::document;

const SECRET: &str = "${{ secrets.";
const CHECKOUT: &str = "actions/checkout";
const MISE_ACTION: &str = "jdx/mise-action";
const SETUP_HELPER: &str = "tailrocks/velnor-new/actions/setup-velnor";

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

pub(super) fn holders_without_release_plz(
    workflow_text: &str,
) -> Result<Option<usize>, Box<dyn Error>> {
    let workflow = document(workflow_text)?;
    if runs_release_plz(&workflow) {
        return Ok(None);
    }
    assert_eq!(violations(&workflow, false)?, Vec::<String>::new());
    Ok(Some(
        jobs(&workflow)?
            .values()
            .filter(|job| holds_authority(&workflow, job))
            .count(),
    ))
}

fn run_starts_with(step: &Value, prefix: &str) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.starts_with(prefix))
}

fn trusted(step: &Value) -> bool {
    uses(step, CHECKOUT)
        || uses(step, SETUP_HELPER)
        || holds_secret(step)
        || run_starts_with(step, "echo \"MBX_CACHE_DIR=")
        || run_starts_with(step, "test -n \"$VERIFIED\"")
        || run_starts_with(step, "velnor-ci fetch ")
}

pub(super) fn token_comes_before_untrusted_steps(helper: &str) -> Result<(), Box<dyn Error>> {
    let files = tag_push_with_private_sources(helper, true)?;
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
        let checkout = steps
            .iter()
            .position(|step| uses(step, CHECKOUT))
            .ok_or_else(|| format!("{id}: no checkout"))?;
        let first_secret = steps
            .iter()
            .position(holds_secret)
            .ok_or_else(|| format!("{id}: no step holds the private token"))?;
        let last_secret = steps
            .iter()
            .rposition(holds_secret)
            .ok_or("no secret step")?;
        let untrusted = steps
            .iter()
            .position(|step| !trusted(step))
            .ok_or_else(|| format!("{id}: every step is trusted"))?;
        assert!(
            checkout < first_secret && last_secret < untrusted,
            "{helper} {id}: checkout {checkout}, first secret {first_secret}, last secret {last_secret}, first untrusted {untrusted}: {}",
            steps[untrusted]["name"]
        );
    }
    assert!(builds > 0);
    Ok(())
}
