// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::lint_lane::{MISE, commands, install_step, repo};
use crate::pipeline::workflow;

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
