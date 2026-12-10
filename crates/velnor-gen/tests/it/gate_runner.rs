// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, WORKFLOW_PATH};
use velnor_render::DELTA_CLEANUP_PATH;
use velnor_rust::{DetectError, Reason};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::yaml_tree::document;

const GATE: &str = "0.1.129";
const BELOW: &str = "0.1.128";
const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const GATE_SET: &str = "ubuntu-26.04-gate";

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

#[test]
fn required_and_cache_jobs_run_on_the_gate_runner_and_builds_keep_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\ngate_runner = '{GATE_SET}'\n");
    let generated = files(GATE, &config)?;
    let workflow = WORKFLOW_PATH;
    assert_eq!(runs_on(&generated, &workflow, "required")?, fenced(GATE_SET));
    assert_eq!(runs_on(&generated, &workflow, "rust-trim")?, fenced(GATE_SET));
    assert_eq!(
        runs_on(&generated, &DELTA_CLEANUP_PATH, "rust-trim")?,
        GATE_SET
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
fn cleanup_runner_takes_precedence_over_the_gate_runner() -> TestResult {
    let config =
        format!("runner = '{SCALE_SET}'\ngate_runner = '{GATE_SET}'\ncleanup_runner = 'velnor-box'\n");
    let generated = files(GATE, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced(GATE_SET)
    );
    assert_eq!(
        runs_on(&generated, &DELTA_CLEANUP_PATH, "rust-trim")?,
        "velnor-box"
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
