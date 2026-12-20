// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView, StepKind, WORKFLOW_PATH};
use velnor_render::DELTA_CLEANUP_PATH;
use velnor_rust::{DetectError, HostingError, LOCK_PATH, Reason, pin_lock};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::lock::{COMMIT_FILE, SUMS};
use crate::yaml_tree::document;

pub(crate) const GATE: &str = "0.1.130";
const SWEEP: &str = "0.1.131";
const BELOW: &str = "0.1.128";
pub(crate) const SCALE_SET: &str = "ubuntu-26.04-scale-set";
pub(crate) const GATE_SET: &str = "ubuntu-26.04-gate";
const POOL: &str = "ubuntu-26.04-pool";
const CONFIG: &str = ".velnor/rust-ci.toml";

fn run(
    pin: &str,
    config: &str,
) -> Result<Result<BTreeMap<RepoPath, String>, GenerateError>, Box<dyn Error>> {
    Ok(expected_files(&pinned(pin, config)?))
}

fn files(pin: &str, config: &str) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    run(pin, config)?.map_err(|error| format!("{pin} {config:?}: {error}").into())
}

pub(crate) fn reason_of(error: GenerateError) -> Result<Reason, Box<dyn Error>> {
    match error {
        GenerateError::Detect(DetectError::Invalid { reason, .. }) => Ok(reason),
        other => Err(format!("not a configuration refusal: {other}").into()),
    }
}

pub(crate) fn refusal(config: &str) -> Result<Reason, Box<dyn Error>> {
    match run(GATE, config)? {
        Ok(_) => Err(format!("accepted: {config:?}").into()),
        Err(error) => reason_of(error),
    }
}

pub(crate) fn shared_key(reason: Reason) -> Result<&'static str, Box<dyn Error>> {
    match reason {
        Reason::Hosting(HostingError::GateShares { key, .. }) => Ok(key),
        other => Err(format!("not a shared gate: {other}").into()),
    }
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

pub(crate) fn repinned(
    mut view: RepoView,
    prefix: Option<String>,
) -> Result<RepoView, Box<dyn Error>> {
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

#[test]
fn required_and_cache_jobs_run_on_the_gate_runner_and_builds_keep_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared(GATE_SET));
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
        .filter(|(id, _)| !matches!(id.as_str(), "required" | "rust-trim" | "rust-trim-closed"));
    assert!(builds.clone().count() > 0, "{text}");
    assert!(
        builds.clone().all(|(_, job)| !job["runs-on"]
            .as_str()
            .is_some_and(|on| on.contains(GATE_SET))),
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
fn cleanup_runner_is_ignored_once_the_sweep_replaces_the_workflow() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\ncleanup_runner = 'velnor-box'\n{}",
        declared(GATE_SET)
    );
    let generated = files(SWEEP, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced(GATE_SET)
    );
    assert!(!generated.contains_key(&DELTA_CLEANUP_PATH));
    assert!(!runs_on(&generated, &WORKFLOW_PATH, "rust-trim-closed")?.contains("velnor-box"));
    Ok(())
}

#[test]
fn a_persistent_build_pool_needs_an_ephemeral_gate_for_immediate_closed_cleanup() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared(GATE_SET));
    let generated = files(SWEEP, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "rust-trim-closed")?,
        fenced(GATE_SET)
    );
    let undeclared = files(SWEEP, &format!("runner = '{SCALE_SET}'\n"))?;
    let workflow = document(undeclared.get(&WORKFLOW_PATH).ok_or("no workflow")?)?;
    assert!(workflow["jobs"].get("rust-trim-closed").is_none());
    assert!(
        workflow["on"]["pull_request"]["types"]
            .as_array()
            .is_some_and(|types| types.iter().all(|event| event != "closed"))
    );
    assert!(
        workflow["jobs"]["rust-trim"]["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|step| step["run"]
                .as_str()
                .is_some_and(|run| run.contains("trim-deltas --sweep")))
    );
    Ok(())
}

#[test]
fn an_unset_gate_runner_keeps_required_on_the_runner() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n");
    let generated = files(GATE, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced(SCALE_SET)
    );
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_refused_when_hosted_is_false() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nhosted = false\n{}",
        declared("ubuntu-26.04")
    );
    let reason = refusal(&config)?;
    assert!(
        matches!(reason, Reason::Hosting(HostingError::GateHosted(_))),
        "{reason}"
    );
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_equal_to_the_fork_fallback_is_refused() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared("ubuntu-26.04"));
    let reason = refusal(&config)?;
    assert!(
        matches!(reason, Reason::Hosting(HostingError::GateHosted(_))),
        "{reason}"
    );
    Ok(())
}

#[test]
fn a_self_hosted_gate_runner_is_accepted_when_hosted_is_false() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nhosted = false\n{}",
        declared(GATE_SET)
    );
    let generated = files(GATE, &config)?;
    assert_eq!(
        runs_on(&generated, &WORKFLOW_PATH, "required")?,
        fenced(GATE_SET)
    );
    Ok(())
}

#[test]
fn the_key_is_refused_by_a_helper_pin_below_its_gate() -> TestResult {
    let error = run(BELOW, &declared(GATE_SET))?.err().ok_or("accepted")?;
    let GenerateError::ConfigKeyHelperTooOld { key, first, .. } = &error else {
        return Err(format!("unexpected error: {error}").into());
    };
    assert_eq!(*key, "gate_runner");
    assert_eq!(*first, (0, 1, 130));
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
    let config = format!(
        "runner = '{SCALE_SET}'\ntrusted_runner = '{GATE_SET}'\n{}",
        declared(GATE_SET)
    );
    assert_eq!(shared_key(refusal(&config)?)?, "trusted_runner");
    Ok(())
}

#[test]
fn a_gate_runner_on_another_platform_than_the_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = 'ubuntu-26.04-arm-scale-set'\n{}",
        declared(GATE_SET)
    );
    let reason = refusal(&config)?;
    assert!(
        matches!(
            reason,
            Reason::InvalidValue {
                key: "gate_runner",
                ..
            }
        ),
        "{reason}"
    );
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
        let reason = refusal(&config)?;
        assert!(
            matches!(reason, Reason::Hosting(HostingError::GateHosted(_))),
            "{label}: {reason}"
        );
    }
    Ok(())
}

fn gate_step_allowed(kind: &StepKind) -> bool {
    matches!(
        kind,
        StepKind::InstallHelper(_)
            | StepKind::Verdict { .. }
            | StepKind::FailWhenANeedFailed
            | StepKind::CarryRequiredVerdict(_)
            | StepKind::CacheTrim { .. }
            | StepKind::CacheVerify { .. }
            | StepKind::CacheResult(_)
            | StepKind::CacheBudget(_)
            | StepKind::CacheSweep(_)
            | StepKind::DownloadMetrics(_)
            | StepKind::CheckMetrics { .. }
            | StepKind::CachePurgePrivate
            | StepKind::SayDraftFailed
            | StepKind::FailOnDraftRun
    )
}

#[test]
fn gate_jobs_run_only_allowlisted_steps_in_every_sample() -> TestResult {
    let mut checked = 0;
    for sample in sample_dirs(&samples())? {
        let name = sample_name(&sample);
        let view = repinned(load(&sample)?, Some(declared(GATE_SET)))?;
        let facts = velnor_rust::detect(&view).map_err(|error| format!("{name}: {error}"))?;
        let gate = facts.config.gate_runner.clone();
        for job in velnor_rust::plan(&facts)
            .jobs
            .iter()
            .filter(|job| job.runs_on == gate)
        {
            checked += 1;
            if let Some(step) = job.steps.iter().find(|step| !gate_step_allowed(&step.kind)) {
                return Err(format!(
                    "{name} {:?}: {:?} is not an allowlisted gate step",
                    job.id, step.kind
                )
                .into());
            }
        }
    }
    assert!(checked > 0, "no gate job in any sample");
    Ok(())
}
