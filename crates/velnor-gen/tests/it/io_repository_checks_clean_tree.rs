// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::facts::TestResult;
use crate::golden_modes::copy;

const TASK: &str = "test-clean-tree";
const TOOLS: &str = "/usr/bin:/bin";

struct Repository(PathBuf);

impl Repository {
    fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!("velnor-gen-clean-tree-{tag}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(&path)?;
        let repository = Self(path);
        repository.git(&["init", "-q"])?;
        fs::copy(root().join(".gitignore"), repository.0.join(".gitignore"))?;
        fs::write(repository.0.join("README.md"), "tracked\n")?;
        repository.commit()?;
        Ok(repository)
    }

    fn git(&self, arguments: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
        let output = Command::new(crate::setup_action::program("git"))
            .args(["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
            .args(arguments)
            .current_dir(&self.0)
            .output()?;
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        Ok(())
    }

    fn commit(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.git(&["add", "--all", "--force", "."])?;
        self.git(&["commit", "-q", "--allow-empty", "-m", "baseline"])
    }

    fn write(&self, path: &str, content: &str) -> TestResult {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().ok_or("parent")?)?;
        fs::write(file, content)?;
        Ok(())
    }

    fn check(&self, script: &str) -> Result<Output, Box<dyn std::error::Error>> {
        Ok(Command::new(crate::setup_action::program("bash")).args(["-e", "-c", script]).current_dir(&self.0).env("PATH", TOOLS).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").output()?)
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn steps() -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let workflow: Value = crate::yaml_tree::document(&fs::read_to_string(root().join(".github/workflows/repository-checks.yml"))?)?;
    let jobs = workflow["jobs"].as_object().ok_or("jobs")?;
    let job = jobs
        .values()
        .find(|job| job["steps"].as_array().is_some_and(|steps| steps.iter().any(|step| step["run"].as_str().is_some_and(|run| run.contains("nextest") && run.contains("velnor-gen")))))
        .ok_or("no job of repository-checks.yml runs the velnor-gen tests")?;
    Ok(job["steps"].as_array().cloned().unwrap_or_default())
}

fn clean_step() -> Result<String, Box<dyn std::error::Error>> {
    let steps = steps()?;
    let last = steps.last().ok_or("steps")?;
    let test = steps.iter().position(|step| step["run"].as_str().is_some_and(|run| run.contains("nextest") && run.contains("velnor-gen"))).ok_or("test step")?;
    assert_eq!(test, steps.len() - 2, "the tests and then the tree check must be the last two steps of the job");
    assert!(last["if"].is_null() && last["continue-on-error"].is_null(), "the tree check must run unconditionally after the tests and fail the job");
    Ok(last["run"].as_str().ok_or("the tree check has no run")?.to_owned())
}

fn report(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

#[test]
fn the_tree_check_passes_a_clean_tree_with_a_target_directory() -> TestResult {
    let script = clean_step()?;
    let repository = Repository::new("clean")?;
    repository.write("target/debug/build.o", "object")?;
    let output = repository.check(&script)?;
    assert_eq!(output.status.code(), Some(0), "{}", report(&output));
    assert_eq!(report(&output), "");
    Ok(())
}

#[test]
fn the_tree_check_passes_when_target_is_a_symlink_that_the_runner_excludes() -> TestResult {
    let script = clean_step()?;
    let repository = Repository::new("symlink")?;
    let cache = std::env::temp_dir().join(format!("velnor-gen-clean-tree-cache-{}", std::process::id()));
    fs::create_dir_all(cache.join("debug"))?;
    fs::write(repository.0.join(".git/info/exclude"), "/target\n")?;
    std::os::unix::fs::symlink(&cache, repository.0.join("target"))?;
    let output = repository.check(&script);
    fs::remove_dir_all(&cache).ok();
    let output = output?;
    assert_eq!(output.status.code(), Some(0), "{}", report(&output));
    Ok(())
}

#[test]
fn the_tree_check_fails_and_names_every_kind_of_change() -> TestResult {
    let script = clean_step()?;
    for (kind, path, content, printed) in [
        ("an untracked file", "untracked.txt", "new", "untracked.txt"),
        ("a modified tracked file", "README.md", "changed\n", "README.md"),
        ("an ignored cache", ".cache/entry", "x", ".cache/"),
        ("an ignored archive-guard file", ".velnor/archive-guard/state", "x", ".velnor/archive-guard/"),
        ("an ignored staging directory", "generator/samples/.velnor-gen-1/file", "x", "generator/samples/.velnor-gen-1/"),
        ("a nested target directory", "crates/one/target/debug/x", "x", "crates/one/target/debug/x"),
    ] {
        let repository = Repository::new("dirty")?;
        repository.write("target/debug/build.o", "object")?;
        repository.write(path, content)?;
        let output = repository.check(&script)?;
        assert_eq!(output.status.code(), Some(1), "{kind}: {}", report(&output));
        let shown = report(&output);
        assert!(shown.contains(printed), "{kind}: {printed} is not printed:\n{shown}");
        assert!(!shown.contains("!! target/"), "{kind}: target/ is printed:\n{shown}");
    }
    Ok(())
}

#[test]
fn the_tree_check_fails_outside_a_git_repository() -> TestResult {
    let script = clean_step()?;
    let directory = std::env::temp_dir().join(format!("velnor-gen-clean-tree-nogit-{}", std::process::id()));
    fs::create_dir_all(&directory)?;
    let output = Command::new(crate::setup_action::program("bash")).args(["-e", "-c", &script]).current_dir(&directory).env("PATH", TOOLS).env("GIT_CEILING_DIRECTORIES", &directory).env_remove("GIT_DIR").output()?;
    fs::remove_dir_all(&directory).ok();
    assert_ne!(output.status.code(), Some(0), "a check that cannot read the tree passed:\n{}", report(&output));
    Ok(())
}

#[test]
fn a_bless_spawned_without_the_ci_variables_leaves_a_dirty_tree_that_the_check_reports() -> TestResult {
    let script = clean_step()?;
    let repository = Repository::new("bless")?;
    for name in ["single-crate", "release-bin"] {
        copy(&root().join("generator/samples").join(name), &repository.0.join("generator/samples").join(name))?;
    }
    repository.commit()?;
    let clean = repository.check(&script)?;
    assert_eq!(clean.status.code(), Some(0), "{}", report(&clean));
    let golden = "generator/samples/single-crate/expected/.github/workflows/ci.yml";
    repository.write(golden, "stale\n")?;
    repository.commit()?;
    let blessed = Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .arg("--root")
        .arg(&repository.0)
        .arg("bless")
        .env_remove("CI")
        .env_remove("GITHUB_ACTIONS")
        .output()?;
    assert_eq!(blessed.status.code(), Some(0), "{}", report(&blessed));
    let output = repository.check(&script)?;
    assert_eq!(output.status.code(), Some(1), "{}", report(&output));
    assert!(report(&output).contains(golden), "{}", report(&output));
    Ok(())
}

#[test]
fn the_local_task_runs_the_same_tests_and_the_same_check() -> TestResult {
    let steps = steps()?;
    let [.., test, check] = steps.as_slice() else { return Err("steps".into()) };
    let mise: toml::Value = toml::from_str(&fs::read_to_string(root().join("mise.toml"))?)?;
    let task = mise["tasks"][TASK]["run"].as_str().ok_or("mise.toml has no test-clean-tree task")?;
    let test = test["run"].as_str().ok_or("run")?;
    let check = check["run"].as_str().ok_or("run")?;
    let test_at = task.find(test.trim_end()).ok_or("the task does not run the tests of the workflow step")?;
    let check_at = task.find(check.trim_end()).ok_or("the task does not run the tree check of the workflow step")?;
    assert!(test_at < check_at, "the task checks the tree before running the tests");
    Ok(())
}
