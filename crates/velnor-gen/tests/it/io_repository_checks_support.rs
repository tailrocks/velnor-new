// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

pub(crate) const BASELINE: [&str; 3] = ["START_HEAD", "START_CONFIG", "START_GITLINKS"];

pub(crate) fn task(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mise: toml::Value = toml::from_str(&fs::read_to_string(root().join("mise.toml"))?)?;
    let task = mise["tasks"].get(name).ok_or_else(|| format!("mise.toml has no task {name}"))?;
    assert_eq!(task["shell"].as_str(), Some("bash -c"), "{name}: the blocks use bash syntax");
    Ok(task["run"].as_str().ok_or_else(|| format!("the task {name} has no run"))?.to_owned())
}

pub(crate) fn report(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

pub(crate) struct Check {
    pub(crate) record: String,
    pub(crate) verify: String,
}

pub(crate) fn check_steps() -> Result<Check, Box<dyn std::error::Error>> {
    Ok(Check { record: task("tree-clean-record")?, verify: task("tree-clean-verify")? })
}

fn baseline(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.to_owned(), value.to_owned())).collect()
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

    pub(crate) fn record_tamper_verify(&self, check: &Check, tamper: &str) -> Result<Output, Box<dyn std::error::Error>> {
        self.record_tamper_verify_under(check, tamper, &[])
    }

    pub(crate) fn record_tamper_verify_under(&self, check: &Check, tamper: &str, ambient: &[(String, String)]) -> Result<Output, Box<dyn std::error::Error>> {
        let mut env = self.record_under(check, ambient)?;
        env.extend(ambient.iter().cloned());
        if !tamper.is_empty() {
            let done = self.run_script(tamper, ambient)?;
            assert_eq!(done.status.code(), Some(0), "the tamper script itself must run: {}", report(&done));
        }
        self.run_script(&check.verify, &env)
    }

    pub(crate) fn record(&self, check: &Check) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
        self.record_under(check, &[])
    }

    fn record_under(&self, check: &Check, ambient: &[(String, String)]) -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
        let recorded = self.run_script(&check.record, ambient)?;
        assert_eq!(recorded.status.code(), Some(0), "the record task must pass on a clean tree: {}", report(&recorded));
        let written = baseline(&String::from_utf8(recorded.stdout)?);
        let mut env = Vec::new();
        for name in BASELINE {
            let value = written.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
            env.push((name.to_owned(), value.ok_or_else(|| format!("the record task wrote no {name}"))?));
        }
        Ok(env)
    }

    pub(crate) fn verify(&self, check: &Check, env: &[(String, String)]) -> Result<Output, Box<dyn std::error::Error>> {
        self.run_script(&check.verify, env)
    }

    pub(crate) fn verify_without_record(&self, check: &Check) -> Result<Output, Box<dyn std::error::Error>> {
        let env: Vec<(String, String)> = BASELINE.iter().map(|name| ((*name).to_owned(), String::new())).collect();
        self.run_script(&check.verify, &env)
    }
}
