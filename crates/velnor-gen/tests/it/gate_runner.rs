// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView, WORKFLOW_PATH};
use velnor_render::DELTA_CLEANUP_PATH;
use velnor_rust::{DetectError, LOCK_PATH, Reason, pin_lock};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::lock::{COMMIT_FILE, SUMS};
use crate::yaml_tree::document;

const GATE: &str = "0.1.129";
const BELOW: &str = "0.1.128";
const SCALE_SET: &str = "ubuntu-26.04-scale-set";
pub(crate) const GATE_SET: &str = "ubuntu-26.04-gate";
const POOL: &str = "ubuntu-26.04-pool";
const CONFIG: &str = ".velnor/rust-ci.toml";

const REPIN_REFUSALS: [(&str, &str); 3] = [
    ("image-ghcr", "seals the private sources"),
    ("nested-generator-root", "without archive digests"),
    ("velnor-new", "without archive digests"),
];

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
        "${{{{ (github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id) && (!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository) && '{label}' || 'ubuntu-26.04' }}}}"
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

pub(crate) fn declared(label: &str) -> String {
    format!("gate_runner = {{ labels = ['{label}'], ephemeral = true }}\n")
}

pub(crate) fn repinned(mut view: RepoView, prefix: Option<String>) -> Result<RepoView, Box<dyn Error>> {
    let path = RepoPath::new(CONFIG)?;
    if let Some(line) = prefix {
        let mut config = line.into_bytes();
        if let Some(existing) = view.files.get(&path) {
            config.extend_from_slice(existing);
        }
        view.files.insert(path, config);
    }
    view.tracked_paths.insert(LOCK_PATH);
    view.files.insert(
        LOCK_PATH,
        pin_lock(GATE, COMMIT_FILE, SUMS, None)?.into_bytes(),
    );
    Ok(view)
}

fn sample_name(sample: &Path) -> &str {
    sample
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn outside_the_allowlist(job: &serde_json::Value) -> Option<String> {
    if ["container", "services", "uses"]
        .iter()
        .any(|key| job.get(*key).is_some())
    {
        return Some("a container, service or called workflow".to_owned());
    }
    job["steps"].as_array().into_iter().flatten().find_map(|step| {
        if let Some(uses) = step["uses"].as_str() {
            return (!uses.contains("setup-velnor")).then(|| format!("an action {uses}"));
        }
        let run = step["run"].as_str()?;
        let build_tool = ["cargo", "docker", "mise", "rustup", "git "].iter().any(|tool| run.contains(tool));
        build_tool.then(|| format!("a build tool in a run step: {run}"))
    })
}

#[test]
fn required_and_cache_jobs_run_on_the_gate_runner_and_builds_keep_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared(GATE_SET));
    let generated = files(GATE, &config)?;
    let workflow = WORKFLOW_PATH;
    assert_eq!(runs_on(&generated, &workflow, "required")?, fenced(GATE_SET));
    assert_eq!(runs_on(&generated, &workflow, "rust-trim")?, fenced(GATE_SET));
    let text = generated.get(&workflow).ok_or("no ci workflow")?;
    let parsed = document(text)?;
    let builds = parsed["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, _)| !matches!(id.as_str(), "required" | "rust-trim"));
    assert!(builds.clone().count() > 0, "{text}");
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
    let config = format!(
        "runner = '{SCALE_SET}'\ncleanup_runner = 'velnor-box'\n{}",
        declared(GATE_SET)
    );
    let generated = files(GATE, &config)?;
    assert_eq!(runs_on(&generated, &WORKFLOW_PATH, "required")?, fenced(GATE_SET));
    assert_eq!(runs_on(&generated, &DELTA_CLEANUP_PATH, "rust-trim")?, "velnor-box");
    Ok(())
}

#[test]
fn the_cleanup_workflow_stays_on_runner_when_gate_runner_is_set() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared(GATE_SET));
    let generated = files(GATE, &config)?;
    assert_eq!(runs_on(&generated, &DELTA_CLEANUP_PATH, "rust-trim")?, SCALE_SET);
    Ok(())
}

#[test]
fn an_unset_gate_runner_keeps_required_on_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n");
    let generated = files(GATE, &config)?;
    assert_eq!(runs_on(&generated, &WORKFLOW_PATH, "required")?, fenced(SCALE_SET));
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_refused_when_hosted_is_false() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nhosted = false\n{}",
        declared("ubuntu-26.04")
    );
    let message = run(GATE, &config)?.err().ok_or("accepted")?.to_string();
    assert!(message.contains("gate_runner"), "{message}");
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_equal_to_the_fork_fallback_is_refused() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared("ubuntu-26.04"));
    let message = run(GATE, &config)?.err().ok_or("accepted")?.to_string();
    assert!(message.contains("same pool as fork_runner"), "{message}");
    Ok(())
}

#[test]
fn a_self_hosted_gate_runner_is_accepted_when_hosted_is_false() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nhosted = false\n{}",
        declared(GATE_SET)
    );
    let generated = files(GATE, &config)?;
    assert_eq!(runs_on(&generated, &WORKFLOW_PATH, "required")?, fenced(GATE_SET));
    Ok(())
}

#[test]
fn the_key_is_refused_by_a_helper_pin_below_its_gate() -> TestResult {
    let error = run(BELOW, &declared(GATE_SET))?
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
    for value in [
        "",
        "${{ vars.GATE }}",
        "velnor-gate ",
        "[velnor-gate]",
        "ubuntu-26.04-gate/x",
        "ubuntu-26.04-gate:x",
    ] {
        let config = declared(value);
        let error = run(GATE, &config)?.err().ok_or("accepted")?;
        let GenerateError::Detect(DetectError::Invalid {
            reason: Reason::InvalidValue { key, .. },
            ..
        }) = &error
        else {
            return Err(format!("{value:?}: unexpected error: {error}").into());
        };
        assert_eq!(*key, "gate_runner", "{value:?}");
    }
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_trusted_pool_is_refused() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\ntrusted_runner = '{GATE_SET}'\n{}", declared(GATE_SET));
    let error = run(GATE, &config)?.err().ok_or("accepted")?;
    assert!(error.to_string().contains("trusted_runner"), "{error}");
    Ok(())
}

#[test]
fn a_gate_runner_on_another_platform_than_the_runner_is_refused() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared("ubuntu-26.04-arm"));
    let error = run(GATE, &config)?.err().ok_or("accepted")?;
    assert!(error.to_string().contains("gate_runner"), "{error}");
    Ok(())
}

#[test]
fn the_trusted_pool_does_not_replace_the_gate_runner() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\ntrusted_runner = '{POOL}'\n{}",
        declared(GATE_SET)
    );
    let generated = files(GATE, &config)?;
    for job in ["required", "rust-trim"] {
        let on = runs_on(&generated, &WORKFLOW_PATH, job)?;
        assert!(on.contains(GATE_SET) && !on.contains(POOL), "{job}: {on}");
    }
    Ok(())
}

#[test]
fn a_gate_runner_is_accepted_under_self_hosted_only_when_declared_ephemeral() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\n{}",
        declared(GATE_SET)
    );
    let generated = files(GATE, &config)?;
    let on = runs_on(&generated, &WORKFLOW_PATH, "required")?;
    assert!(on.contains(GATE_SET), "{on}");
    Ok(())
}

#[test]
fn a_hosted_gate_runner_is_refused_under_self_hosted_only_for_every_spelling() -> TestResult {
    for label in ["ubuntu-26.04", "ubuntu-26.04-arm", "macos-15"] {
        let config = format!(
            "runner = '{SCALE_SET}'\nself_hosted_only = true\n{}",
            declared(label)
        );
        let message = run(GATE, &config)?.err().ok_or("accepted")?.to_string();
        assert!(message.contains("gate_runner"), "{label}: {message}");
    }
    Ok(())
}

#[test]
fn no_job_with_a_checkout_container_or_build_step_runs_on_the_gate_runner() -> TestResult {
    let mut checked = 0;
    for sample in sample_dirs(&samples())? {
        let name = sample_name(&sample);
        let view = repinned(load(&sample)?, Some(declared(GATE_SET)))?;
        let generated = match expected_files(&view) {
            Ok(generated) => {
                if REPIN_REFUSALS.iter().any(|(known, _)| *known == name) {
                    return Err(format!("{name} no longer refuses the re-pin: drop it from REPIN_REFUSALS").into());
                }
                generated
            }
            Err(error) => {
                let message = error.to_string();
                match REPIN_REFUSALS.iter().find(|(known, _)| *known == name) {
                    Some((_, reason)) if message.contains(reason) && !message.contains("gate_runner") => continue,
                    _ => return Err(format!("{name}: {message}").into()),
                }
            }
        };
        for (path, text) in generated.iter().filter(|(path, _)| path.as_str().starts_with(".github/workflows/")) {
            let jobs = document(text)?;
            for (id, job) in jobs["jobs"].as_object().into_iter().flatten() {
                let on_gate = job["runs-on"].as_str().is_some_and(|on| on.contains(GATE_SET));
                if on_gate && let Some(violation) = outside_the_allowlist(job) {
                    return Err(format!("{path} {id} runs on the gate runner with {violation}").into());
                }
                checked += usize::from(on_gate);
            }
        }
    }
    assert!(checked > 0, "no gate job in any sample");
    Ok(())
}
