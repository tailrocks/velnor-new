// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_model::{PathGlob, RepoPath};
use velnor_rust::wanted_files;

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

#[test]
fn the_ci_job_that_runs_the_task_is_planned_by_the_inputs_of_velnor_gen() -> TestResult {
    let config: toml::Value = toml::from_str(&fs::read_to_string(root().join(".velnor/rust-ci.toml"))?)?;
    let lint = config["lint"]
        .as_array()
        .and_then(|lints| lints.iter().find(|lint| lint.get("task").and_then(toml::Value::as_str) == Some("test-clean-tree")))
        .ok_or("rust-ci.toml has no lint that runs the test-clean-tree task")?;
    assert_eq!(lint["kind"].as_str(), Some("mise-task"));
    assert!(lint["inputs"].as_array().is_some_and(|inputs| !inputs.is_empty()), "the lint has no inputs, so it would run on every pull request");
    let workflow = fs::read_to_string(root().join(".github/workflows/repository-checks.yml"))?;
    assert!(!workflow.contains("nextest"), "repository-checks.yml must not run the velnor-gen tests outside the planned job");
    Ok(())
}

fn walk_sources(directory: &Path, found: &mut Vec<PathBuf>) -> TestResult {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            walk_sources(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

const ACCESSORS: [&str; 8] = ["root().join(", "repository_root().join(", "root.join(", "repo.join(", "source.join(", "repo_file(", "read(", "repo("];
const UNSCANNABLE: [&str; 1] = ["crates"];

fn tracked_paths() -> Result<BTreeSet<RepoPath>, Box<dyn std::error::Error>> {
    let output = Command::new(crate::setup_action::program("git")).args(["ls-files", "-z"]).current_dir(root()).output()?;
    assert!(output.status.success(), "git ls-files: {}", String::from_utf8_lossy(&output.stderr));
    Ok(output.stdout.split(|byte| *byte == 0).filter(|name| !name.is_empty()).filter_map(|name| RepoPath::new(std::str::from_utf8(name).ok()?).ok()).collect())
}

fn repository_reads() -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["tests/it", "tests/guard"] {
        walk_sources(&manifest.join(folder), &mut files)?;
    }
    let mut reads: BTreeSet<String> = UNSCANNABLE.iter().map(|path| (*path).to_owned()).collect();
    reads.extend(wanted_files(&tracked_paths()?).iter().map(|path| path.as_str().to_owned()));
    for file in files {
        for line in fs::read_to_string(file)?.lines() {
            let accessed = ACCESSORS.iter().any(|accessor| line.contains(accessor));
            for literal in line.split('"').skip(1).step_by(2) {
                let mut path = literal.trim_start_matches('/');
                while let Some(rest) = path.strip_prefix("../") {
                    path = rest;
                }
                let path = path.trim_end_matches('/');
                if matches!(path, "" | "." | ".." | ".git") || !(accessed || literal.starts_with("../../") || literal.starts_with("/../../")) || !root().join(path).exists() {
                    continue;
                }
                reads.insert(path.to_owned());
            }
        }
    }
    Ok(reads)
}

#[test]
fn the_inputs_of_the_ci_job_cover_every_repository_path_the_velnor_gen_tests_read() -> TestResult {
    let config: toml::Value = toml::from_str(&fs::read_to_string(root().join(".velnor/rust-ci.toml"))?)?;
    let inputs: Vec<PathGlob> = config["lint"]
        .as_array()
        .and_then(|lints| lints.iter().find(|lint| lint.get("task").and_then(toml::Value::as_str) == Some("test-clean-tree")))
        .and_then(|lint| lint["inputs"].as_array())
        .ok_or("the test-clean-tree lint has no inputs")?
        .iter()
        .filter_map(|input| input.as_str())
        .map(PathGlob::new)
        .collect::<Result<_, _>>()?;
    let reads = repository_reads()?;
    for known in ["actions/setup-velnor/action.yml", "docs/rust-ci.md", ".mise-version", "mise.toml", ".config/nextest.toml", "crates/velnor-ci/tests/it", ".github/workflows/ci.yml"] {
        assert!(reads.contains(known), "the scan of the test sources no longer finds the read of {known}: {reads:?}");
    }
    let uncovered: Vec<&String> = reads.iter().filter(|read| RepoPath::new(read.as_str()).is_ok_and(|path| !inputs.iter().any(|input| input.matches(&path)))).collect();
    assert!(uncovered.is_empty(), "the velnor-gen tests read repository paths that no input of the test-clean-tree lint covers: {uncovered:?}");
    Ok(())
}
