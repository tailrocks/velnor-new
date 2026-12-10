// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::process::Command;

use crate::facts::TestResult;
use crate::golden_modes::copy;
use crate::io_repository_checks_support::{BASELINE, Repository, TOOLS, check_steps, report, root, task};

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
    let env: Vec<(&str, &str)> = BASELINE.iter().map(|name| (*name, "x")).collect();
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
fn the_local_task_records_then_tests_then_verifies() -> TestResult {
    let run = task("test-clean-tree")?;
    let at = |needle: &str| run.find(needle).ok_or_else(|| format!("the task does not run {needle}"));
    let (record, tests, verify) = (at("mise run --skip-tools --quiet tree-clean-record")?, at("cargo nextest run --locked -j 4 -p velnor-gen")?, at("mise run --skip-tools --quiet tree-clean-verify")?);
    assert!(record < tests && tests < verify, "the task must record, then test, then verify");
    Ok(())
}

fn closure(metadata: &serde_json::Value, start: &str) -> BTreeSet<String> {
    let members: BTreeMap<&str, &serde_json::Value> = metadata["roots"]
        .as_object()
        .into_iter()
        .flat_map(|roots| roots.values())
        .flat_map(|root| root["members"].as_array().into_iter().flatten())
        .filter_map(|member| Some((member["name"].as_str()?, member)))
        .collect();
    let mut seen = BTreeSet::new();
    let mut todo = vec![start.to_owned()];
    while let Some(name) = todo.pop() {
        let Some(member) = members.get(name.as_str()) else { continue };
        if seen.insert(name) {
            let paths = member["dependencies"].as_array().into_iter().flatten();
            todo.extend(paths.filter(|dependency| !dependency["manifest"].is_null()).filter_map(|dependency| dependency["name"].as_str().map(str::to_owned)));
        }
    }
    seen.into_iter().filter_map(|name| members[name.as_str()]["manifest"].as_str()?.strip_suffix("/Cargo.toml").map(|folder| format!("{folder}/**"))).collect()
}

#[test]
fn the_ci_job_that_runs_the_task_is_planned_by_the_inputs_of_velnor_gen() -> TestResult {
    let config: toml::Value = toml::from_str(&fs::read_to_string(root().join(".velnor/rust-ci.toml"))?)?;
    let lint = config["lint"]
        .as_array()
        .and_then(|lints| lints.iter().find(|lint| lint.get("task").and_then(toml::Value::as_str) == Some("test-clean-tree")))
        .ok_or("rust-ci.toml has no lint that runs the test-clean-tree task")?;
    assert_eq!(lint["kind"].as_str(), Some("mise-task"));
    let inputs: BTreeSet<String> = lint["inputs"].as_array().ok_or("the lint has no inputs, so it would run on every pull request")?.iter().filter_map(|input| input.as_str().map(str::to_owned)).collect();
    let metadata: serde_json::Value = serde_json::from_str(&fs::read_to_string(root().join(".velnor/rust-metadata.json"))?)?;
    let folders: BTreeSet<String> = inputs.iter().filter(|input| input.starts_with("crates/")).cloned().collect();
    assert_eq!(folders, closure(&metadata, "velnor-gen"), "the crate folders in inputs must be the workspace dependency closure of velnor-gen, dev dependencies included");
    let workflow = fs::read_to_string(root().join(".github/workflows/repository-checks.yml"))?;
    assert!(!workflow.contains("nextest"), "repository-checks.yml must not run the velnor-gen tests outside the planned job");
    Ok(())
}
