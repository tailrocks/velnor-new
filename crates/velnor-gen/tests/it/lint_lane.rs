// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::pipeline::{view, workflow};

const SCALE_SET: &str = "ubuntu-26.04-scale-set";
pub(crate) const MISE: &str = "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\njactionlint = \"2.4.0\"\nshellcheck = \"0.11.0\"\n\"github:asamarts/alint\" = \"0.22.1\"\n\n[tasks.lint-generator-samples]\nrun = \"jactionlint\"\n\n[tasks.check]\nrun = \"true\"\n";
pub(crate) const LINT: &str = "[[lint]]\nkind = 'jactionlint'\nconfig = '.github/jactionlint.yaml'\n\n[[lint]]\nkind = 'alint'\nconfig = '.alint.yml'\nprobe = 'scripts/alint-line-cap-probe.sh'\n\n[[lint]]\nkind = 'mise-task'\ntask = 'lint-generator-samples'\ntools = ['jactionlint']\ntimeout_minutes = 5\n";
pub(crate) const LINT_OWN: &str = "[[lint]]\njob = 'own'\nkind = 'jactionlint'\nconfig = '.github/jactionlint.yaml'\n\n[[lint]]\njob = 'own'\nkind = 'alint'\nconfig = '.alint.yml'\nprobe = 'scripts/alint-line-cap-probe.sh'\n\n[[lint]]\njob = 'own'\nkind = 'mise-task'\ntask = 'lint-generator-samples'\ntools = ['jactionlint']\ntimeout_minutes = 5\n";
pub(crate) const IDS: &[&str] = &[
    "lint-jactionlint",
    "lint-alint",
    "lint-lint-generator-samples",
];

pub(crate) fn repo(config: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    repo.files
        .insert(RepoPath::new("mise.toml")?, MISE.as_bytes().to_vec());
    crate::pipeline::pin_for_keys(&mut repo)?;
    Ok(repo)
}

pub(crate) fn rendered(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    workflow(&repo(config)?)
}

fn jobs(config: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&rendered(config)?)?["jobs"].clone())
}

pub(crate) fn runs(job: &Value) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["run"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn install_args(job: &Value) -> Option<&str> {
    job["steps"]
        .as_array()?
        .iter()
        .find(|step| step["name"] == "Install tools")?["with"]["install_args"]
        .as_str()
}

pub(crate) fn install_step(job: &Value) -> &Value {
    job["steps"]
        .as_array()
        .and_then(|steps| {
            steps.iter().find(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with("jdx/mise-action"))
            })
        })
        .unwrap_or(&Value::Null)
}

pub(crate) fn commands(job: &Value) -> Vec<String> {
    runs(job)
        .into_iter()
        .filter(|run| !run.contains("MBX_CACHE_DIR"))
        .collect()
}

pub(crate) fn all_install_args(job: &Value) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step["name"] == "Install tools")
        .filter_map(|step| step["with"]["install_args"].as_str().map(str::to_owned))
        .collect()
}

pub(crate) fn steps_mentioning(job: &Value, needle: &str) -> Vec<Value> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|step| step.to_string().contains(needle))
        .cloned()
        .collect()
}

pub(crate) fn uses(job: &Value) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["uses"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn every_lint_entry_renders_one_fenced_least_privilege_job_that_waits_for_nothing() -> TestResult {
    let jobs = jobs(&format!("runner = '{SCALE_SET}'\n{LINT_OWN}"))?;
    let fence = "${{ (github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id) && (!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository) && 'ubuntu-26.04-scale-set' || 'ubuntu-26.04' }}";
    for id in IDS.iter().copied() {
        let job = &jobs[id];
        assert!(job.is_object(), "{id} missing");
        assert_eq!(job["runs-on"].as_str(), Some(fence), "{id}");
        assert_eq!(
            job["permissions"],
            serde_json::json!({"contents": "read"}),
            "{id}"
        );
        assert!(job["needs"].is_null(), "{id} must not wait for the plan");
        assert!(job["environment"].is_null(), "{id}");
        assert!(job["if"].as_str().is_some(), "{id}");
        assert_eq!(
            job["steps"][0]["with"]["persist-credentials"], false,
            "{id}"
        );
        assert!(
            uses(job).iter().all(
                |action| action.split_once('@').is_some_and(|(_, reference)| {
                    reference.len() == 40 && reference.bytes().all(|b| b.is_ascii_hexdigit())
                })
            ),
            "{id}: {:?}",
            uses(job)
        );
    }
    assert_eq!(jobs["lint-lint-generator-samples"]["timeout-minutes"], 5);
    assert_eq!(jobs["lint-alint"]["timeout-minutes"], 10);
    Ok(())
}

#[test]
fn a_hosted_runner_needs_no_fence_for_lint_jobs() -> TestResult {
    let jobs = jobs(&format!(
        "runner = 'ubuntu-26.04'\nhosted = true\n{LINT_OWN}"
    ))?;
    for id in IDS.iter().copied() {
        assert_eq!(jobs[id]["runs-on"].as_str(), Some("ubuntu-26.04"), "{id}");
    }
    Ok(())
}

#[test]
fn each_lint_job_runs_its_tool_as_one_command_or_one_pinned_action() -> TestResult {
    let jobs = jobs(LINT_OWN)?;
    assert_eq!(
        commands(&jobs["lint-jactionlint"]),
        [
            "jactionlint --config-file .github/jactionlint.yaml --format github --strict-exit --no-online --no-color --pyflakes= --shellcheck=shellcheck"
        ]
    );
    let install = install_step(&jobs["lint-jactionlint"]);
    assert_eq!(install["with"]["install_args"], "jactionlint shellcheck");
    assert_eq!(
        commands(&jobs["lint-alint"]),
        [
            "alint --format github --config .alint.yml --fail-on-warning check .",
            "bash scripts/alint-line-cap-probe.sh"
        ]
    );
    let install = install_step(&jobs["lint-alint"]);
    assert!(install["with"]["install_args"]
        .as_str()
        .is_some_and(|tools| tools.contains("alint")));
    assert_eq!(
        commands(&jobs["lint-lint-generator-samples"]),
        ["mise run --force --skip-tools lint-generator-samples"]
    );
    let install = install_step(&jobs["lint-lint-generator-samples"]);
    assert_eq!(install["with"]["install_args"], "jactionlint");
    Ok(())
}

#[test]
fn alint_installs_its_additional_mise_tools() -> TestResult {
    let config =
        "[[lint]]\njob = 'own'\nkind = 'alint'\nconfig = '.alint.yml'\ntools = ['jactionlint']\n";
    let jobs = jobs(config)?;
    assert_eq!(
        install_args(&jobs["lint-alint"]),
        Some("github:asamarts/alint jactionlint")
    );
    assert_eq!(
        commands(&jobs["lint-alint"]),
        ["alint --format github --config .alint.yml --fail-on-warning check ."]
    );
    Ok(())
}

#[test]
fn a_mise_task_without_tools_installs_mise_but_no_tools() -> TestResult {
    let config = "[[lint]]\njob = 'own'\nkind = 'mise-task'\ntask = 'check'\n";
    let jobs = jobs(config)?;
    let install = install_step(&jobs["lint-check"]);
    assert_eq!(install["with"]["install"], false);
    assert!(install["with"]["install_args"].is_null());
    Ok(())
}

#[test]
fn a_mise_task_installs_the_configured_backend_qualified_tool_key() -> TestResult {
    let config =
        "[[lint]]\njob = 'own'\nkind = 'mise-task'\ntask = 'check'\ntools = ['cargo-nextest']\n";
    let jobs = jobs(config)?;
    let install = install_step(&jobs["lint-check"]);
    assert_eq!(
        install["with"]["install_args"],
        "aqua:nextest-rs/nextest/cargo-nextest"
    );
    Ok(())
}

#[test]
fn the_alint_job_checks_the_repo_then_proves_the_line_cap_rejects_a_seeded_file() -> TestResult {
    let jobs = jobs(LINT_OWN)?;
    let steps = jobs["lint-alint"]["steps"]
        .as_array()
        .ok_or("alint job has no steps")?;
    let order: Vec<&str> = steps
        .iter()
        .filter_map(|step| step["run"].as_str())
        .filter(|run| !run.contains("MBX_CACHE_DIR"))
        .collect();
    assert_eq!(order.len(), 2);
    assert!(order[0].ends_with("--fail-on-warning check ."));
    assert_eq!(order[1], "bash scripts/alint-line-cap-probe.sh");
    Ok(())
}

#[test]
fn the_jactionlint_job_fails_the_job_on_any_finding_in_the_workflows() -> TestResult {
    let jobs = jobs(LINT_OWN)?;
    let command = commands(&jobs["lint-jactionlint"]).join("\n");
    for flag in ["--strict-exit", "--format github", "--no-online"] {
        assert!(command.contains(flag), "{flag} missing from {command}");
    }
    assert!(!command.contains("||") && !command.contains("continue"));
    let run = jobs["lint-jactionlint"]["steps"]
        .as_array()
        .and_then(|steps| {
            steps.iter().find(|step| {
                step["run"]
                    .as_str()
                    .is_some_and(|run| run.starts_with("jactionlint"))
            })
        })
        .ok_or("no jactionlint run step")?;
    assert!(run["continue-on-error"].is_null(), "{run}");
    Ok(())
}

#[test]
fn a_repository_without_lint_entries_renders_no_lint_job() -> TestResult {
    let jobs = jobs("")?;
    assert!(
        jobs.as_object()
            .is_some_and(|jobs| jobs.keys().all(|id| !id.starts_with("lint-")))
    );
    Ok(())
}

fn helper_gate_repo(config: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut repo = repo(config)?;
    let mise = MISE.replace(
        "[tasks.lint-generator-samples]",
        "bun = '1.4.5'\n\n[tasks.lint-generator-samples]",
    );
    repo.files
        .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
    repo.files.insert(
        RepoPath::new("scripts/run-helper-gates.ts")?,
        b"#!/usr/bin/env bun\n".to_vec(),
    );
    repo.executables
        .insert(RepoPath::new("scripts/run-helper-gates.ts")?);
    repo.tracked_paths
        .insert(RepoPath::new("scripts/run-helper-gates.ts")?);
    crate::pipeline::pin_for_keys(&mut repo)?;
    Ok(repo)
}

#[test]
fn helper_gates_isolate_bun_and_run_the_base_verdict_before_candidate_tests() -> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = true\n[[lint]]\nid = 'helper-gates'\njob = 'own'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\n";
    let repo = helper_gate_repo(config)?;
    let jobs = crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone();
    let job = &jobs["lint-helper-gates"];
    let install = install_step(job);
    assert_eq!(install["with"]["install_args"], "bun@1.4.5");
    assert_eq!(install["with"]["install"], true);
    for key in ["cache", "env", "export_path", "add_shims_to_path"] {
        assert_eq!(install["with"][key], false, "{key}");
    }
    assert_eq!(
        install["with"]["working_directory"],
        "${{ runner.temp }}"
    );
    assert_eq!(install["env"]["MISE_NO_CONFIG"], "1");
    let commands = commands(job);
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(commands[0].contains("exec bun@1.4.5 -- bun"));
    assert!(commands[0].contains("$VELNOR_HELPER_GATES_CI"));
    assert!(commands[1].contains("exec bun@1.4.5 -- bun"));
    assert!(commands[1].contains("test ./scripts/*helper-gates*.test.ts"));
    assert!(commands.iter().all(|command| {
        !command.contains("mise run") && !command.contains("run-helper-gates.ts")
    }));
    for step in job["steps"].as_array().into_iter().flatten() {
        assert!(step["continue-on-error"].is_null(), "{step}");
    }
    Ok(())
}

#[test]
fn a_tracked_registry_adds_the_helper_gates_job_without_any_lint_entry() -> TestResult {
    let mut repo = helper_gate_repo("runner = 'ubuntu-26.04'\nhosted = true\n")?;
    repo.tracked_paths
        .insert(RepoPath::new("crates/velnor-gen/helper-gates.tsv")?);
    let lock = String::from_utf8(repo.files.remove(&velnor_rust::LOCK_PATH).ok_or("no helper lock")?)?;
    repo.files.insert(
        velnor_rust::LOCK_PATH,
        lock.replace("0.1.99", "0.1.132").into_bytes(),
    );
    let jobs = crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone();
    assert!(jobs["lint-helper-gates"].is_object());
    assert!(
        jobs["required"]["needs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|need| need == "lint-helper-gates")
    );
    Ok(())
}

#[test]
fn a_registry_removed_while_the_gate_sources_remain_is_refused() -> TestResult {
    let mut repo = helper_gate_repo("runner = 'ubuntu-26.04'\nhosted = true\n")?;
    repo.tracked_paths
        .insert(RepoPath::new("crates/velnor-model/src/helper_gate.rs")?);
    let error = workflow(&repo).err().map(|error| error.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("crates/velnor-gen/helper-gates.tsv")
                && text.contains("is required while crates/velnor-model/src/helper_gate.rs is tracked")),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn helper_gates_resolve_bun_for_an_opaque_runner_label_from_its_declared_os() -> TestResult {
    let mut repo = helper_gate_repo(
        "runner = 'velnor-box'\nos = 'linux'\n[[lint]]\nid = 'helper-gates'\njob = 'own'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\n",
    )?;
    let mise = MISE.replace(
        "[tasks.lint-generator-samples]",
        "bun = { version = '1.4.5', os = ['linux'] }\n\n[tasks.lint-generator-samples]",
    );
    repo.files
        .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
    let jobs = crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone();
    assert_eq!(install_step(&jobs["lint-helper-gates"])["with"]["install_args"], "bun@1.4.5");
    Ok(())
}

#[test]
fn helper_gates_refuse_a_bun_that_is_not_a_numeric_release() -> TestResult {
    for pin in ["path:/home/runner/work/velnor-new/velnor-new/payload", "1.4.5-canary", "1.4"] {
        let mut repo = helper_gate_repo(
            "runner = 'ubuntu-26.04'\nhosted = true\n[[lint]]\nid = 'helper-gates'\njob = 'own'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\n",
        )?;
        let mise = MISE.replace(
            "[tasks.lint-generator-samples]",
            &format!("bun = '{pin}'\n\n[tasks.lint-generator-samples]"),
        );
        repo.files
            .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
        crate::pipeline::pin_for_keys(&mut repo)?;
        let error = workflow(&repo).err().map(|error| error.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|text| text.contains("installs Bun from a release")),
            "{pin}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn helper_gates_refuse_two_locked_bun_versions_instead_of_panicking() -> TestResult {
    let mut repo = helper_gate_repo(
        "runner = 'ubuntu-26.04'\nhosted = true\n[[lint]]\nid = 'helper-gates'\njob = 'own'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\n",
    )?;
    let mise = MISE.replace(
        "[tasks.lint-generator-samples]",
        "bun = ['1.4.5', '1.4.6']\n\n[tasks.lint-generator-samples]",
    );
    repo.files
        .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
    let error = workflow(&repo).err().map(|error| error.to_string());
    assert!(
        error
            .as_deref()
            .is_some_and(|text| text.contains("installs one locked Bun version")),
        "{error:?}"
    );
    Ok(())
}
