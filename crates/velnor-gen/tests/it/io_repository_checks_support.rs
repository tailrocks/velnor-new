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

    pub(crate) fn check(&self, script: &str) -> Result<Output, Box<dyn std::error::Error>> {
        fs::create_dir_all(self.runner_temp())?;
        Ok(Command::new(crate::setup_action::program("bash"))
            .args(["-e", "-c", script])
            .current_dir(&self.0)
            .env("PATH", TOOLS)
            .env("RUNNER_TEMP", self.runner_temp())
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()?)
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
