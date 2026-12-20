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
    assert_eq!(install["with"]["install"], false);
    assert!(install["with"]["install_args"].is_null(), "{install}");
    for key in ["cache", "env", "export_path", "add_shims_to_path"] {
        assert_eq!(install["with"][key], false, "{key}");
    }
    assert_eq!(install["with"]["working_directory"], "${{ runner.temp }}");
    assert_eq!(install["env"]["MISE_NO_CONFIG"], "1");
    let steps = job["steps"].as_array().ok_or("steps")?;
    let names: Vec<_> = steps
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Check out",
            "Install mise",
            "Install the Bun the base commit locks",
            "Run the base-owned helper gates",
            "Run the helper-gate regression suites",
        ]
    );
    let commands = commands(job);
    assert_eq!(commands.len(), 3, "{commands:?}");
    assert!(commands[1].contains("$VELNOR_HELPER_GATES_CI"));
    assert!(commands[2].starts_with("PATH=\"$RUNNER_TEMP/helper-gates-bun:$PATH\" "));
    assert!(commands[2].contains("test ./scripts/*helper-gates*.test.ts"));
    for command in &commands[1..] {
        assert!(
            command.contains(
                "\"$RUNNER_TEMP/helper-gates-bun/bun\" --no-env-file --config=/dev/null "
            ),
            "{command}"
        );
        assert!(!command.contains("mise"), "{command}");
    }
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
    let lock = String::from_utf8(
        repo.files
            .remove(&velnor_rust::LOCK_PATH)
            .ok_or("no helper lock")?,
    )?;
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
                && text.contains(
                    "is required while crates/velnor-model/src/helper_gate.rs is tracked"
                )),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn the_helper_gates_install_bun_from_the_base_lock_with_checksums_enforced() -> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = true\n[[lint]]\nid = 'helper-gates'\njob = 'own'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\n";
    let jobs = crate::yaml_tree::document(&workflow(&helper_gate_repo(config)?)?)?["jobs"].clone();
    let step = jobs["lint-helper-gates"]["steps"]
        .as_array()
        .ok_or("steps")?
        .iter()
        .find(|step| step["name"] == "Install the Bun the base commit locks")
        .ok_or("no Bun install step")?;
    assert_eq!(
        step["run"],
        "bash --noprofile --norc -e -o pipefail -c \"$VELNOR_HELPER_GATES_BUN\""
    );
    let run = step["env"]["VELNOR_HELPER_GATES_BUN"]
        .as_str()
        .ok_or("script")?;
    for needle in [
        "git show \"$commit:mise.lock\"",
        "MISE_LOCKED=1",
        "MISE_GLOBAL_CONFIG_FILE=",
        "MISE_CEILING_PATHS=",
        "isolated install \"bun@$version\"",
        "refs/remotes/origin/%s",
    ] {
        assert!(run.contains(needle), "{needle}");
    }
    assert!(!run.contains("${{"), "{run}");
    for name in [
        "VELNOR_HELPER_GATES_EVENT",
        "VELNOR_HELPER_GATES_BASE_REF",
        "VELNOR_HELPER_GATES_MERGE_BASE_REF",
        "VELNOR_HELPER_GATES_PUSH_BEFORE",
    ] {
        assert!(
            step["env"][name]
                .as_str()
                .is_some_and(|value| value.starts_with("${{")),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn the_bun_pin_of_the_candidate_does_not_change_the_helper_gates_job() -> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = true\n";
    let rendered = |pin: &str| -> Result<String, Box<dyn std::error::Error>> {
        let mut repo = helper_gate_repo(config)?;
        let mise = MISE.replace(
            "[tasks.lint-generator-samples]",
            &format!("bun = '{pin}'\n\n[tasks.lint-generator-samples]"),
        );
        repo.files
            .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
        crate::pipeline::pin_for_keys(&mut repo)?;
        workflow(&repo)
    };
    let held = rendered("1.4.5")?;
    assert_eq!(held, rendered("1.4.6")?);
    assert_eq!(
        held,
        rendered("path:/home/runner/work/velnor-new/velnor-new/payload")?
    );
    assert!(!held.contains("bun@1."), "{held}");
    Ok(())
}

#[test]
fn a_helper_gates_lint_is_never_folded_into_the_lane_job_whatever_its_timeout() -> TestResult {
    let config = "runner = 'ubuntu-26.04'\nhosted = true\n[[lint]]\nid = 'helper-gates'\nkind = 'mise-task'\ntask = './scripts/run-helper-gates.ts'\ntools = ['bun']\ntimeout_minutes = 5\n";
    let jobs = crate::yaml_tree::document(&workflow(&helper_gate_repo(config)?)?)?["jobs"].clone();
    assert!(jobs["lint-helper-gates"].is_object(), "{jobs}");
    let folded = jobs["rust"]["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|step| step["name"] == "Install the Bun the base commit locks");
    assert!(!folded);
    Ok(())
}
