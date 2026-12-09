// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use crate::facts::TestResult;
use crate::golden_modes::copy;
use crate::io_repository_checks_support::{Repository, TOOLS, check_steps, report, root, steps};

const TASK: &str = "test-clean-tree";

const SCRIPT_DIRTY: &str = "mkdir -p target/debug && echo object > target/debug/build.o";

#[test]
fn the_tree_check_passes_a_clean_tree_with_a_target_directory() -> TestResult {
    let repository = Repository::new("clean")?;
    let output = repository.record_tamper_verify(&check_steps()?, SCRIPT_DIRTY)?;
    assert_eq!(output.status.code(), Some(0), "{}", report(&output));
    assert_eq!(report(&output), "");
    Ok(())
}

#[test]
fn the_tree_check_passes_when_target_is_a_symlink_that_the_runner_excludes() -> TestResult {
    let repository = Repository::new("symlink")?;
    let script = "mkdir -p \"$RUNNER_TEMP/cache/debug\" && echo /target >> .git/info/exclude && ln -s \"$RUNNER_TEMP/cache\" target";
    let output = repository.record_tamper_verify(&check_steps()?, script)?;
    assert_eq!(output.status.code(), Some(0), "{}", report(&output));
    Ok(())
}

#[test]
fn the_tree_check_fails_and_names_every_kind_of_change() -> TestResult {
    let check = check_steps()?;
    for (kind, path, content, printed) in [
        ("an untracked file", "untracked.txt", "new", "untracked.txt"),
        ("a modified tracked file", "README.md", "changed\n", "README.md"),
        ("an ignored cache", ".cache/entry", "x", ".cache/"),
        ("an ignored archive-guard file", ".velnor/archive-guard/state", "x", ".velnor/archive-guard/"),
        ("an ignored staging directory", "generator/samples/.velnor-gen-1/file", "x", "generator/samples/.velnor-gen-1/"),
        ("a nested target directory", "crates/one/target/debug/x", "x", "crates/one/target/debug/x"),
    ] {
        let repository = Repository::new("dirty")?;
        let script = format!("{SCRIPT_DIRTY} && mkdir -p \"$(dirname '{path}')\" && printf '%s' '{content}' > '{path}'");
        let output = repository.record_tamper_verify(&check, &script)?;
        assert_eq!(output.status.code(), Some(1), "{kind}: {}", report(&output));
        let shown = report(&output);
        assert!(shown.contains(printed), "{kind}: {printed} is not printed:\n{shown}");
        assert!(!shown.contains("!! target/"), "{kind}: target/ is printed:\n{shown}");
    }
    Ok(())
}

#[test]
fn the_tree_check_fails_outside_a_git_repository() -> TestResult {
    let check = check_steps()?;
    let directory = std::env::temp_dir().join(format!("velnor-gen-clean-tree-nogit-{}", std::process::id()));
    fs::create_dir_all(&directory)?;
    let env: Vec<(String, String)> = check.verify_env.iter().map(|(name, _)| (name.clone(), "x".to_owned())).collect();
    let output = Command::new(crate::setup_action::program("bash"))
        .args(["-e", "-c", &check.verify])
        .current_dir(&directory)
        .env("PATH", TOOLS)
        .env("GIT_CEILING_DIRECTORIES", &directory)
        .env_remove("GIT_DIR")
        .envs(env)
        .output()?;
    fs::remove_dir_all(&directory).ok();
    assert_ne!(output.status.code(), Some(0), "a check that cannot read the tree passed:\n{}", report(&output));
    Ok(())
}

#[test]
fn a_bless_spawned_without_the_ci_variables_leaves_a_dirty_tree_that_the_check_reports() -> TestResult {
    let check = check_steps()?;
    let repository = Repository::new("bless")?;
    for name in ["single-crate", "release-bin"] {
        copy(&root().join("generator/samples").join(name), &repository.0.join("generator/samples").join(name))?;
    }
    repository.commit()?;
    let baseline = repository.record(&check)?;
    let clean = repository.verify(&check, &baseline)?;
    assert_eq!(clean.status.code(), Some(0), "{}", report(&clean));
    let golden = "generator/samples/single-crate/expected/.github/workflows/ci.yml";
    repository.write(golden, "stale\n")?;
    repository.commit()?;
    let baseline = repository.record(&check)?;
    let blessed = Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .arg("--root")
        .arg(&repository.0)
        .arg("bless")
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .output()?;
    assert_eq!(blessed.status.code(), Some(0), "{}", report(&blessed));
    let output = repository.verify(&check, &baseline)?;
    assert_eq!(output.status.code(), Some(1), "{}", report(&output));
    assert!(report(&output).contains(golden), "{}", report(&output));
    Ok(())
}

#[test]
fn the_local_task_runs_the_same_record_tests_and_check() -> TestResult {
    let steps = steps()?;
    let [.., record, test, check] = steps.as_slice() else { return Err("steps".into()) };
    let mise: toml::Value = toml::from_str(&fs::read_to_string(root().join("mise.toml"))?)?;
    let task = mise["tasks"][TASK]["run"].as_str().ok_or("mise.toml has no test-clean-tree task")?;
    let at = |step: &serde_json::Value| -> Result<usize, Box<dyn std::error::Error>> {
        let run = step["run"].as_str().ok_or("run")?;
        task.find(run.trim_end()).ok_or_else(|| format!("the task does not run the text of the workflow step:\n{run}").into())
    };
    let (record_at, test_at, check_at) = (at(record)?, at(test)?, at(check)?);
    assert!(record_at < test_at && test_at < check_at, "the task must record, then test, then check");
    assert_eq!(mise["tasks"][TASK]["shell"].as_str(), Some("bash -c"), "the blocks use bash syntax");
    Ok(())
}
