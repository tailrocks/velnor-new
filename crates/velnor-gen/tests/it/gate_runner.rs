// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView, WORKFLOW_PATH};
use velnor_rust::{DetectError, LOCK_PATH, Reason, pin_lock};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::lock::{COMMIT_FILE, SUMS};
use crate::yaml_tree::document;

const GATE: &str = "0.1.129";
const BELOW: &str = "0.1.128";
const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const GATE_SET: &str = "ubuntu-26.04-gate";
const CONFIG: &str = ".velnor/rust-ci.toml";
const REPIN_REFUSED: [&str; 4] = ["image-ghcr", "nested-generator-root", "qualification", "velnor-new"];

fn run(
    pin: &str,
    config: &str,
) -> Result<Result<BTreeMap<RepoPath, String>, GenerateError>, Box<dyn Error>> {
    Ok(expected_files(&pinned(pin, config)?))
}

fn files(pin: &str, config: &str) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    run(pin, config)?.map_err(|error| format!("{pin} {config:?}: {error}").into())
}

fn fenced(label: &str) -> String {
    format!(
        "${{{{ (!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository) && '{label}' || 'ubuntu-26.04' }}}}"
    )
}

fn runs_on(
    files: &BTreeMap<RepoPath, String>,
    path: &RepoPath,
    job: &str,
) -> Result<String, Box<dyn Error>> {
    let text = files.get(path).ok_or_else(|| format!("no {path}"))?;
    let document = document(text)?;
    document["jobs"][job]["runs-on"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{path} {job}: no runs-on").into())
}

fn refused_key(pin: &str, config: &str) -> Result<&'static str, Box<dyn Error>> {
    let error = run(pin, config)?
        .err()
        .ok_or_else(|| format!("{config:?}: accepted"))?;
    let GenerateError::Detect(DetectError::Invalid {
        reason: Reason::InvalidValue { key, .. },
        ..
    }) = &error
    else {
        return Err(format!("{config:?}: unexpected error: {error}").into());
    };
    Ok(*key)
}

fn with_gate(mut view: RepoView) -> Result<RepoView, Box<dyn Error>> {
    let path = RepoPath::new(CONFIG)?;
    let mut config = format!("gate_runner = '{GATE_SET}'\n").into_bytes();
    if let Some(existing) = view.files.get(&path) {
        config.extend_from_slice(existing);
    }
    view.files.insert(path, config);
    view.tracked_paths.insert(LOCK_PATH);
    view.files.insert(
        LOCK_PATH,
        pin_lock(GATE, COMMIT_FILE, SUMS, None)?.into_bytes(),
    );
    Ok(view)
}

fn light_step_violation(job: &serde_json::Value) -> Option<String> {
    let steps = job["steps"].as_array().into_iter().flatten();
    if job.get("container").is_some() {
        return Some("a container".to_owned());
    }
    steps.clone().find_map(|step| {
        let uses = step["uses"].as_str().unwrap_or_default();
        let run = step["run"].as_str().unwrap_or_default();
        if uses.contains("checkout") {
            Some(format!("a checkout step {uses}"))
        } else if run.contains("docker") || run.contains("cargo") {
            Some(format!("a build step: {run}"))
        } else {
            None
        }
    })
}

#[test]
fn required_and_cache_jobs_run_on_the_gate_runner_and_builds_keep_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\ngate_runner = '{GATE_SET}'\n");
    let generated = files(GATE, &config)?;
    let workflow = WORKFLOW_PATH;
    assert_eq!(
        runs_on(&generated, &workflow, "required")?,
        fenced(GATE_SET)
    );
    assert_eq!(
        runs_on(&generated, &workflow, "rust-trim")?,
        fenced(GATE_SET)
    );
    let text = generated.get(&workflow).ok_or("no ci workflow")?;
    let parsed = document(text)?;
    let builds = parsed["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, _)| !matches!(id.as_str(), "required" | "rust-trim"));
    assert!(
        builds
            .clone()
            .all(|(_, job)| !job["runs-on"].as_str().is_some_and(|on| on.contains(GATE_SET))),
        "{text}"
    );
    let scale_set = fenced(SCALE_SET);
    assert!(
        builds
            .clone()
            .all(|(_, job)| job["runs-on"].as_str() == Some(scale_set.as_str())),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_refused_when_hosted_is_false() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\nhosted = false\ngate_runner = 'ubuntu-26.04'\n");
    assert_eq!(refused_key(GATE, &config)?, "gate_runner");
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_accepted_when_hosted_is_unset() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\ngate_runner = 'ubuntu-26.04'\n");
    let generated = files(GATE, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced("ubuntu-26.04")
    );
    Ok(())
}

#[test]
fn a_self_hosted_gate_runner_is_accepted_when_hosted_is_false() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\nhosted = false\ngate_runner = '{GATE_SET}'\n");
    let generated = files(GATE, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced(GATE_SET)
    );
    Ok(())
}

#[test]
fn the_key_is_refused_by_a_helper_pin_below_its_gate() -> TestResult {
    let error = run(BELOW, &format!("gate_runner = '{GATE_SET}'\n"))?
        .err()
        .ok_or("accepted")?;
    let GenerateError::ConfigKeyHelperTooOld { key, first, .. } = &error else {
        return Err(format!("unexpected error: {error}").into());
    };
    assert_eq!(*key, "gate_runner");
    assert_eq!(*first, (0, 1, 129));
    Ok(())
}

#[test]
fn an_invalid_gate_runner_value_is_refused() -> TestResult {
    for value in ["", "${{ vars.GATE }}", "velnor-gate ", "[velnor-gate]"] {
        let config = format!("gate_runner = {}\n", toml::Value::String(value.to_owned()));
        assert_eq!(refused_key(GATE, &config)?, "gate_runner", "{value:?}");
    }
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_trusted_pool_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\ntrusted_runner = '{GATE_SET}'\ngate_runner = '{GATE_SET}'\n"
    );
    assert_eq!(refused_key(GATE, &config)?, "trusted_runner");
    Ok(())
}

#[test]
fn no_job_with_a_checkout_container_or_build_step_runs_on_the_gate_runner() -> TestResult {
    let mut checked = 0;
    for sample in sample_dirs(&samples())? {
        let name = sample.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let view = with_gate(load(&sample)?)?;
        let generated = match expected_files(&view) {
            Ok(generated) => generated,
            Err(_) if REPIN_REFUSED.contains(&name) => continue,
            Err(error) => return Err(format!("{sample:?}: {error}").into()),
        };
        for (path, text) in generated.iter().filter(|(path, _)| path.as_str().starts_with(".github/workflows/")) {
            let jobs = document(text)?;
            for (id, job) in jobs["jobs"].as_object().into_iter().flatten() {
                let on_gate = job["runs-on"]
                    .as_str()
                    .is_some_and(|on| on.contains(GATE_SET));
                if on_gate && let Some(violation) = light_step_violation(job) {
                    return Err(format!("{path} {id} runs on the gate runner with {violation}").into());
                }
                checked += usize::from(on_gate);
            }
        }
    }
    assert!(checked > 0, "no gate job in any sample");
    Ok(())
}
