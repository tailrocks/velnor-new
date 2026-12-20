// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView, WORKFLOW_PATH, WORKFLOWS_CONFIG_PATH};
use velnor_render::DELTA_CLEANUP_PATH;
use velnor_rust::{DetectError, LOCK_PATH, Reason, pin_lock};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::legacy_label::legacy;
use crate::lock::{COMMIT_FILE, SUMS};
use crate::pipeline::view;

const GATE: &str = "0.1.125";
const BELOW: &str = "0.1.124";
const SWEPT: &str = "0.1.131";

type Generated = Result<BTreeMap<RepoPath, String>, GenerateError>;

fn run(pin: &str, config: &str) -> Result<Generated, Box<dyn Error>> {
    Ok(expected_files(&pinned(pin, config)?))
}

fn files(pin: &str, config: &str) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    run(pin, config)?.map_err(|error| format!("{pin} {config:?}: {error}").into())
}

fn trim(pin: &str, config: &str) -> Result<String, Box<dyn Error>> {
    files(pin, config)?
        .remove(&DELTA_CLEANUP_PATH)
        .ok_or_else(|| format!("{pin} {config:?}: no cleanup workflow").into())
}

fn refusal(pin: &str, config: &str) -> Result<String, Box<dyn Error>> {
    match run(pin, config)? {
        Err(error @ GenerateError::CleanupRunnerNeverAdmitsWorkflowRun { .. }) => {
            Ok(error.to_string())
        }
        Err(other) => Err(format!("{config:?}: another error: {other}").into()),
        Ok(_) => Err(format!("{config:?}: accepted").into()),
    }
}

fn quoted(label: &str) -> String {
    toml::Value::String(label.to_owned()).to_string()
}

#[test]
fn cleanup_workflow_uses_cleanup_runner_when_set() -> TestResult {
    let config = "runner = \"velnor-mac\"\ncleanup_runner = \"ubuntu-26.04\"\n";
    let mut generated = files(GATE, config)?;
    let cleanup = generated
        .remove(&DELTA_CLEANUP_PATH)
        .ok_or("no cleanup workflow")?;
    assert!(cleanup.contains("    runs-on: ubuntu-26.04\n"), "{cleanup}");
    assert!(!cleanup.contains("velnor-mac"), "{cleanup}");
    let ci = generated.get(&WORKFLOW_PATH).ok_or("no ci workflow")?;
    assert!(ci.contains("velnor-mac"), "{ci}");
    refusal(GATE, "runner = \"velnor-mac\"\n")?;
    Ok(())
}

#[test]
fn cleanup_workflow_defaults_to_the_runner() -> TestResult {
    let scale_set = trim(GATE, "runner = \"ubuntu-26.04-scale-set\"\n")?;
    assert!(
        scale_set.contains("    runs-on: ubuntu-26.04-scale-set\n"),
        "{scale_set}"
    );
    let hosted = trim(GATE, "")?;
    assert!(hosted.contains("    runs-on: ubuntu-26.04\n"), "{hosted}");
    let below = trim(BELOW, "")?;
    assert!(
        below.contains(&legacy("    runs-on: ubuntu-26.04\n")),
        "{below}"
    );
    Ok(())
}

#[test]
fn a_velnor_mac_cleanup_runner_is_refused() -> TestResult {
    let message = refusal(GATE, "cleanup_runner = \"velnor-mac\"\n")?;
    assert!(message.contains("cleanup_runner"), "{message}");
    assert!(message.contains("workflow_run"), "{message}");
    Ok(())
}

#[test]
fn the_effective_runner_is_refused_when_the_key_is_unset() -> TestResult {
    let message = refusal(GATE, "runner = \"velnor-mac\"\n")?;
    assert!(message.contains("cleanup_runner"), "{message}");
    Ok(())
}

#[test]
fn a_velnor_mac_dash_prefix_is_refused_in_any_letter_case() -> TestResult {
    for label in ["velnor-mac-arm64", "VELNOR-MAC-ARM64"] {
        refusal(GATE, &format!("cleanup_runner = {}\n", quoted(label)))
            .map_err(|error| format!("{label}: {error}"))?;
    }
    Ok(())
}

#[test]
fn velnor_mac_is_refused_in_any_letter_case() -> TestResult {
    refusal(GATE, "cleanup_runner = \"Velnor-Mac\"\n")?;
    Ok(())
}

#[test]
fn other_velnor_labels_are_not_refused_and_render_as_given() -> TestResult {
    for label in ["velnor-machine", "velnor-macos-x", "velnor-linux-x64"] {
        let cleanup = trim(GATE, &format!("cleanup_runner = {}\n", quoted(label)))?;
        assert!(
            cleanup.contains(&format!("    runs-on: {label}\n")),
            "{label}: {cleanup}"
        );
    }
    Ok(())
}

#[test]
fn below_the_gate_a_velnor_mac_runner_renders_as_before() -> TestResult {
    let cleanup = trim(BELOW, "runner = \"velnor-mac\"\n")?;
    assert!(cleanup.contains("    runs-on: velnor-mac\n"), "{cleanup}");
    Ok(())
}

#[test]
fn below_the_gate_the_key_is_refused_by_the_helper_pin() -> TestResult {
    let error = run(BELOW, "cleanup_runner = \"ubuntu-26.04\"\n")?
        .err()
        .ok_or("accepted")?;
    let GenerateError::ConfigKeyHelperTooOld { key, first, .. } = &error else {
        return Err(format!("unexpected error: {error}").into());
    };
    assert_eq!(*key, "cleanup_runner");
    assert_eq!(*first, (0, 1, 125));
    assert!(error.to_string().contains("0.1.125"), "{error}");
    Ok(())
}

#[test]
fn an_invalid_cleanup_runner_value_is_refused() -> TestResult {
    let values = [
        concat!("ubuntu-", "24.04"),
        "",
        "${{ vars.CLEANUP_RUNNER }}",
        "velnor-mac,ubuntu-26.04",
        "velnor-mac ",
        "[velnor-mac]",
    ];
    for value in values {
        let error = run(GATE, &format!("cleanup_runner = {}\n", quoted(value)))?
            .err()
            .ok_or_else(|| format!("{value:?}: accepted"))?;
        let GenerateError::Detect(DetectError::Invalid {
            reason: Reason::InvalidValue { key, .. },
            ..
        }) = &error
        else {
            return Err(format!("{value:?}: unexpected error: {error}").into());
        };
        assert_eq!(*key, "cleanup_runner", "{value:?}");
    }
    Ok(())
}

#[test]
fn a_list_of_runners_is_refused_as_a_config_error() -> TestResult {
    let error = run(GATE, "cleanup_runner = [\"velnor-mac\", \"x\"]\n")?
        .err()
        .ok_or("accepted")?;
    assert!(
        matches!(
            error,
            GenerateError::Detect(DetectError::Invalid {
                reason: Reason::Syntax(_),
                ..
            })
        ),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_velnor_mac_runner_is_accepted_when_no_cleanup_workflow_is_generated() -> TestResult {
    for config in [
        "runner = \"velnor-mac\"\n",
        "runner = \"velnor-mac\"\ncleanup_runner = \"ubuntu-26.04\"\n",
    ] {
        let mut custom = pinned(GATE, config)?;
        let cargo = RepoPath::new(".cargo/config.toml")?;
        custom.tracked_paths.insert(cargo.clone());
        custom
            .files
            .insert(cargo, b"[build]\ntarget-dir = 'build'\n".to_vec());
        let generated = expected_files(&custom).map_err(|error| format!("{config:?}: {error}"))?;
        assert!(generated.contains_key(&WORKFLOW_PATH), "{config:?}");
        assert!(!generated.contains_key(&DELTA_CLEANUP_PATH), "{config:?}");
    }
    Ok(())
}

#[test]
fn a_velnor_mac_runner_is_accepted_from_the_delta_sweep_pin_and_refused_below_it() -> TestResult {
    for config in [
        "runner = \"velnor-mac\"\n",
        "runner = \"velnor-mac\"\ncleanup_runner = \"ubuntu-26.04\"\n",
    ] {
        let generated = files(SWEPT, config)?;
        assert!(generated.contains_key(&WORKFLOW_PATH), "{config:?}");
        assert!(!generated.contains_key(&DELTA_CLEANUP_PATH), "{config:?}");
    }
    refusal("0.1.129", "runner = \"velnor-mac\"\n")?;
    Ok(())
}

#[test]
fn a_velnor_mac_runner_uses_the_hosted_cleanup_runner_for_closed_pull_requests() -> TestResult {
    let config = "runner = 'velnor-mac'\ncleanup_runner = 'ubuntu-26.04'\n";
    let generated = files(SWEPT, config)?;
    let workflow = crate::yaml_tree::document(generated.get(&WORKFLOW_PATH).ok_or("no workflow")?)?;
    let runner = workflow["jobs"]["rust-trim-closed"]["runs-on"]
        .as_str()
        .ok_or("no closed cleanup runner")?;
    assert_eq!(runner, "ubuntu-26.04");
    assert!(
        workflow["on"]["pull_request"]["types"]
            .as_array()
            .is_some_and(|types| types.iter().any(|event| event == "closed"))
    );
    Ok(())
}

#[test]
fn explicitly_self_hosted_labels_are_not_used_for_immediate_closed_cleanup() -> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = false\ncleanup_runner = 'ubuntu-26.04'\n";
    let generated = files(SWEPT, config)?;
    let workflow = crate::yaml_tree::document(generated.get(&WORKFLOW_PATH).ok_or("no workflow")?)?;
    assert!(workflow["jobs"].get("rust-trim-closed").is_none());
    Ok(())
}

#[test]
fn closed_cleanup_requires_a_hosted_runner_with_a_pinned_helper_platform() -> TestResult {
    for (override_runner, want) in [
        ("xcode-26", "ubuntu-26.04"),
        ("ubuntu-26.04-arm", "ubuntu-26.04-arm"),
    ] {
        let config = format!("cleanup_runner = '{override_runner}'\n");
        let generated = files(SWEPT, &config)?;
        let workflow =
            crate::yaml_tree::document(generated.get(&WORKFLOW_PATH).ok_or("no workflow")?)?;
        let job = &workflow["jobs"]["rust-trim-closed"];
        assert_eq!(job["runs-on"], want, "{override_runner}");
        assert_eq!(
            job["permissions"],
            serde_json::json!({"actions": "write", "pull-requests": "read"})
        );
        let condition = job["if"].as_str().ok_or("no closed cleanup condition")?;
        assert!(
            condition.contains("github.event.action == 'closed'"),
            "{condition}"
        );
        assert!(
            condition
                .contains("github.event.pull_request.head.repo.full_name == github.repository"),
            "{condition}"
        );
    }
    Ok(())
}

const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const POOL: &str = "ubuntu-26.04-scale-set-trusted";

fn pooled(cleanup: &str) -> String {
    format!(
        "runner = '{SCALE_SET}'\ntrusted_runner = '{POOL}'\ncleanup_runner = {}\n",
        quoted(cleanup)
    )
}

fn refused_key(config: &str) -> Result<&'static str, Box<dyn Error>> {
    let error = run(GATE, config)?.err().ok_or("accepted")?;
    match error {
        GenerateError::Detect(DetectError::Invalid {
            reason: Reason::InvalidValue { key, .. },
            ..
        }) => Ok(key),
        other => Err(format!("unexpected error: {other}").into()),
    }
}

#[test]
fn a_cleanup_runner_equal_to_the_trusted_pool_is_refused() -> TestResult {
    assert_eq!(refused_key(&pooled(POOL))?, "trusted_runner");
    Ok(())
}

#[test]
fn a_cleanup_runner_equal_to_the_trusted_pool_in_another_case_is_refused() -> TestResult {
    assert_eq!(
        refused_key(&pooled("Ubuntu-26.04-Scale-Set-Trusted"))?,
        "trusted_runner"
    );
    Ok(())
}

#[test]
fn a_cleanup_runner_that_differs_from_the_trusted_pool_is_accepted() -> TestResult {
    let cleanup = trim(GATE, &pooled("ubuntu-26.04"))?;
    assert!(cleanup.contains("    runs-on: ubuntu-26.04\n"), "{cleanup}");
    Ok(())
}

fn linux_only(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let sums: String = SUMS
        .lines()
        .filter(|line| !line.contains("macos-arm64"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    repo.tracked_paths.insert(LOCK_PATH);
    repo.files.insert(
        LOCK_PATH,
        pin_lock(GATE, COMMIT_FILE, &sums, None)?.into_bytes(),
    );
    Ok(repo)
}

fn lacking_macos(config: &str) -> Result<String, Box<dyn Error>> {
    match expected_files(&linux_only(config)?) {
        Err(GenerateError::HelperLockLacksMacos { runner, .. }) => Ok(runner),
        Err(other) => Err(format!("{config:?}: another error: {other}").into()),
        Ok(_) => Err(format!("{config:?}: accepted").into()),
    }
}

#[test]
fn a_macos_cleanup_runner_needs_a_helper_lock_with_a_macos_digest() -> TestResult {
    let named = lacking_macos("runner = 'ubuntu-26.04-scale-set'\ncleanup_runner = 'macos-15'\n")?;
    assert_eq!(named, "macos-15");
    Ok(())
}

#[test]
fn a_linux_cleanup_runner_is_served_by_a_linux_only_helper_lock() -> TestResult {
    let generated = expected_files(&linux_only(
        "runner = 'velnor-linux-x64'\ncleanup_runner = 'velnor-linux-x64-cleanup'\n",
    )?)?;
    assert!(generated.contains_key(&DELTA_CLEANUP_PATH));
    Ok(())
}

#[test]
fn an_undeclared_github_hosted_cleanup_runner_is_accepted_with_a_plain_runs_on() -> TestResult {
    let config = "runner = 'ubuntu-26.04-scale-set'\ncleanup_runner = 'ubuntu-26.04'\n";
    let cleanup = trim(GATE, config)?;
    assert!(cleanup.contains("    runs-on: ubuntu-26.04\n"), "{cleanup}");
    assert!(!cleanup.contains("${{ (!startsWith"), "{cleanup}");
    assert!(
        run(GATE, "runner = 'ubuntu-26.04'\n")?.is_err(),
        "the same label as `runner` needs a hosted declaration"
    );
    Ok(())
}

const DEPLOY: &str = "[[workflow]]\nfile = \"deploy\"\nname = \"Deploy\"\nrunner = \"velnor-box\"\ntrusted_runner = \"velnor-box-trusted\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.job]]\nid = \"check\"\n\n[[workflow.job.step]]\nname = \"Check\"\nrun = \"echo ok\"\n";

fn with_deploy(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = pinned(GATE, config)?;
    repo.files
        .insert(WORKFLOWS_CONFIG_PATH, DEPLOY.as_bytes().to_vec());
    Ok(repo)
}

#[test]
fn a_cleanup_runner_equal_to_a_workflow_trusted_pool_is_refused() -> TestResult {
    for label in ["velnor-box-trusted", "VELNOR-BOX-TRUSTED"] {
        let config = format!("cleanup_runner = {}\n", quoted(label));
        let error = expected_files(&with_deploy(&config)?)
            .err()
            .ok_or_else(|| format!("{label}: accepted"))?;
        let GenerateError::Workflows(inner) = &error else {
            return Err(format!("{label}: unexpected error: {error}").into());
        };
        let text = inner.to_string();
        assert!(text.contains("velnor-box-trusted"), "{label}: {text}");
        assert!(text.contains("runs pull request code"), "{label}: {text}");
    }
    Ok(())
}

#[test]
fn a_cleanup_runner_other_than_a_workflow_trusted_pool_is_accepted() -> TestResult {
    let generated = expected_files(&with_deploy("cleanup_runner = \"velnor-box\"\n")?)?;
    assert!(generated.contains_key(&DELTA_CLEANUP_PATH));
    Ok(())
}
