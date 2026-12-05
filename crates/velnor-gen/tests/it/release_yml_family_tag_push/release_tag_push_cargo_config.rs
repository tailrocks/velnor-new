// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;
use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_render::RELEASE_HELPER_MINT;

use super::tag_push_with_private_sources;
use crate::golden::{sample_dirs, samples};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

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

fn pin() -> Result<String, Box<dyn Error>> {
    let lock = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.velnor/rust-ci.lock"))?;
    lock.lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| "no version in the helper lock".into())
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

fn token_comes_before_untrusted_steps(helper: &str) -> TestResult {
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

#[test]
fn a_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_floor_and_the_pin()
-> TestResult {
    let (major, minor, patch) = RELEASE_HELPER_MINT;
    token_comes_before_untrusted_steps(&format!("{major}.{minor}.{patch}"))?;
    token_comes_before_untrusted_steps(&pin()?)
}
