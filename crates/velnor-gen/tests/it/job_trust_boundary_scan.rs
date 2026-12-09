// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::golden_modes::copy;
use crate::job_trust_boundary_exceptions::entries;
use crate::job_trust_boundary_probe::Probe;
use crate::job_trust_boundary_view::REPOSITORY_WORKFLOWS_ROOT;

pub(crate) const SECRET_SCAN: &str = "job_trust_boundary::no_job_that_references_a_secret_runs_repository_code";
pub(crate) const TOKEN_SCAN: &str = "job_trust_boundary::no_token_or_verdict_step_follows_repository_code_in_the_same_job";
pub(crate) const WRITE_SCAN: &str = "job_trust_boundary::no_job_that_holds_a_write_permission_runs_repository_code";
pub(crate) const ENV_SCAN: &str = "job_trust_boundary::no_credentialed_job_has_an_unreviewed_env";

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(tag: &str) -> Probe<Self> {
        let path = std::env::temp_dir().join(format!("velnor-gen-exception-{tag}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

pub(crate) fn scan(test: &str, samples: Option<&Path>, repository: Option<&Path>) -> Probe<Output> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(["--exact", test]);
    if let Some(samples) = samples {
        command.env("VELNOR_GOLDEN_SAMPLES_ROOT", samples);
    }
    if let Some(repository) = repository {
        command.env(REPOSITORY_WORKFLOWS_ROOT, repository);
    }
    Ok(command.output()?)
}

pub(crate) fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

pub(crate) fn samples_copy(scratch: &Scratch, extra: &[&str]) -> Probe<PathBuf> {
    let samples = scratch.0.join("samples");
    let names: BTreeSet<&str> = entries()
        .filter_map(|entry| entry.workflow.split('/').next())
        .filter(|name| *name != "repository")
        .chain(["image-ghcr"])
        .chain(extra.iter().copied())
        .collect();
    for name in names {
        copy(&crate::golden::samples().join(name), &samples.join(name))?;
    }
    Ok(samples)
}

/// The repository's workflows in a scratch repository, with the scripts the excepted jobs run: the shapes pin
/// their digests, which are read from two levels above the workflows.
pub(crate) fn workflows_copy(scratch: &Scratch) -> Probe<PathBuf> {
    let root = scratch.0.join("repo");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    copy(&source.join(".github/workflows"), &root.join(".github/workflows"))?;
    copy(&source.join("qualification"), &root.join("qualification"))?;
    Ok(root.join(".github/workflows"))
}

pub(crate) fn golden_path(samples: &Path, sample: &str, file: &str) -> PathBuf {
    samples.join(sample).join("expected/.github/workflows").join(file)
}

pub(crate) fn write_json(path: &Path, workflow: &Value, header: Option<&str>) -> Probe<()> {
    let body = workflow.to_string();
    fs::write(path, header.map_or(body.clone(), |header| format!("{header}\n{body}\n")))?;
    Ok(())
}

pub(crate) fn passes(label: &str, output: &Output) {
    assert!(output.status.success(), "{label}: the scan must pass:\n{}", text(output));
}

pub(crate) fn fails_naming(label: &str, output: &Output, needles: &[&str]) {
    let report = text(output);
    assert!(!output.status.success(), "{label}: the scan still passes:\n{report}");
    for needle in needles {
        assert!(report.contains(needle), "{label}: the failure does not name {needle}:\n{report}");
    }
}
