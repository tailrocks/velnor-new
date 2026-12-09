// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::facts::TestResult;

pub(crate) const TOOLS: &str = "/usr/bin:/bin";

pub(crate) struct Repository(pub(crate) PathBuf);

impl Repository {
    pub(crate) fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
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

    pub(crate) fn git(&self, arguments: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
        let output = Command::new(crate::setup_action::program("git"))
            .args(["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"])
            .args(arguments)
            .current_dir(&self.0)
            .output()?;
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        Ok(())
    }

    pub(crate) fn commit(&self) -> Result<(), Box<dyn std::error::Error>> {
        self.git(&["add", "--all", "--force", "."])?;
        self.git(&["commit", "-q", "--allow-empty", "-m", "baseline"])
    }

    pub(crate) fn write(&self, path: &str, content: &str) -> TestResult {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().ok_or("parent")?)?;
        fs::write(file, content)?;
        Ok(())
    }

    pub(crate) fn runner_temp(&self) -> PathBuf {
        PathBuf::from(format!("{}-runner-temp", self.0.display()))
    }
}

impl Drop for Repository {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
        fs::remove_dir_all(self.runner_temp()).ok();
    }
}

pub(crate) fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(crate) fn steps() -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let workflow: Value = crate::yaml_tree::document(&fs::read_to_string(root().join(".github/workflows/repository-checks.yml"))?)?;
    let jobs = workflow["jobs"].as_object().ok_or("jobs")?;
    let job = jobs
        .values()
        .find(|job| job["steps"].as_array().is_some_and(|steps| steps.iter().any(|step| step["run"].as_str().is_some_and(|run| run.contains("nextest") && run.contains("velnor-gen")))))
        .ok_or("no job of repository-checks.yml runs the velnor-gen tests")?;
    Ok(job["steps"].as_array().cloned().unwrap_or_default())
}

pub(crate) fn report(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// The three steps of the `velnor-gen-tree-clean` job that the tree check is made of.
pub(crate) struct Check {
    pub(crate) record: String,
    pub(crate) verify: String,
    pub(crate) verify_env: Vec<(String, String)>,
}

pub(crate) fn check_steps() -> Result<Check, Box<dyn std::error::Error>> {
    let steps = steps()?;
    let [.., record, tests, verify] = steps.as_slice() else { return Err("the job needs the record, test and check steps".into()) };
    assert_eq!(record["id"], "record", "the record step must have the id record");
    assert!(tests["run"].as_str().is_some_and(|run| run.contains("nextest") && run.contains("velnor-gen")), "the tests sit between the record and the check");
    assert!(verify["if"].is_null() && verify["continue-on-error"].is_null(), "the tree check must run unconditionally after the tests and fail the job");
    let env = verify["env"].as_object().ok_or("the tree check takes its baseline through env:")?;
    let verify_env = env.iter().map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned())).collect();
    Ok(Check {
        record: record["run"].as_str().ok_or("the record step has no run")?.to_owned(),
        verify: verify["run"].as_str().ok_or("the tree check has no run")?.to_owned(),
        verify_env,
    })
}

/// The values of a `GITHUB_OUTPUT` file, in the `name=value` form and the `name<<DELIMITER` form.
fn outputs(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some((name, delimiter)) = line.split_once("<<") {
            let value: Vec<&str> = lines.by_ref().take_while(|next| *next != delimiter).collect();
            found.push((name.to_owned(), value.join("\n")));
        } else if let Some((name, value)) = line.split_once('=') {
            found.push((name.to_owned(), value.to_owned()));
        }
    }
    found
}

impl Repository {
    pub(crate) fn run_script(&self, script: &str, env: &[(String, String)]) -> Result<Output, Box<dyn std::error::Error>> {
        fs::create_dir_all(self.runner_temp())?;
        Ok(Command::new(crate::setup_action::program("bash"))
            .args(["-e", "-c", script])
            .current_dir(&self.0)
            .env("PATH", TOOLS)
            .env("RUNNER_TEMP", self.runner_temp())
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .envs(env.iter().map(|(name, value)| (name, value)))
            .output()?)
    }

    /// Runs the record step, then `tamper` (what a test could do), then the check, resolving only
    /// `${{ steps.record.outputs.NAME }}` references in the check's `env:`; any other value fails the test.
    pub(crate) fn record_tamper_verify(&self, check: &Check, tamper: &str) -> Result<Output, Box<dyn std::error::Error>> {
        let env = self.record(check)?;
        if !tamper.is_empty() {
            let done = self.run_script(tamper, &[])?;
            assert_eq!(done.status.code(), Some(0), "the tamper script itself must run: {}", report(&done));
        }
        self.run_script(&check.verify, &env)
    }

    /// Runs the record step and returns the environment that the check receives from its outputs.
    pub(crate) fn record(&self, check: &Check) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
        let output_file = self.runner_temp().join("github-output");
        fs::create_dir_all(self.runner_temp())?;
        fs::write(&output_file, "")?;
        let github_output = vec![("GITHUB_OUTPUT".to_owned(), output_file.display().to_string())];
        let recorded = self.run_script(&check.record, &github_output)?;
        assert_eq!(recorded.status.code(), Some(0), "the record step must pass on a clean tree: {}", report(&recorded));
        let written = outputs(&fs::read_to_string(&output_file)?);
        let mut env = Vec::new();
        for (name, value) in &check.verify_env {
            let output = value
                .strip_prefix("${{ steps.record.outputs.")
                .and_then(|rest| rest.strip_suffix(" }}"))
                .ok_or_else(|| format!("the check env {name} is {value:?}, not a steps.record.outputs reference"))?;
            let resolved = written.iter().find(|(key, _)| key == output).map(|(_, value)| value.clone());
            env.push((name.clone(), resolved.ok_or_else(|| format!("the record step wrote no output {output}"))?));
        }
        Ok(env)
    }

    pub(crate) fn verify(&self, check: &Check, env: &[(String, String)]) -> Result<Output, Box<dyn std::error::Error>> {
        self.run_script(&check.verify, env)
    }

    pub(crate) fn verify_without_record(&self, check: &Check) -> Result<Output, Box<dyn std::error::Error>> {
        let env: Vec<(String, String)> = check.verify_env.iter().map(|(name, _)| (name.clone(), String::new())).collect();
        self.run_script(&check.verify, &env)
    }
}
