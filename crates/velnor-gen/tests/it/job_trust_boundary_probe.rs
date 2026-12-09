// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use serde_json::Value;

use crate::facts::TestResult;
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_credential::{credential_env_violations, write_job_violations};

pub(crate) type Probe<T> = Result<T, Box<dyn Error>>;

pub(crate) struct Findings {
    pub(crate) token: Vec<String>,
    pub(crate) secret: Vec<String>,
    pub(crate) write: Vec<String>,
    pub(crate) env: Vec<String>,
}

impl Findings {
    pub(crate) fn every(&self) -> Vec<String> {
        [&self.token, &self.secret, &self.write, &self.env].into_iter().flatten().cloned().collect()
    }
}

pub(crate) fn findings(workflow: &Value) -> Probe<Findings> {
    let text = workflow.to_string();
    Ok(Findings {
        token: violations(&text)?,
        secret: secret_job_violations(&text)?,
        write: write_job_violations(&text)?,
        env: credential_env_violations(&text)?,
    })
}

pub(crate) fn golden(sample: &str, file: &str) -> Probe<Value> {
    let path = crate::golden::samples().join(sample).join("expected/.github/workflows").join(file);
    Ok(crate::yaml_tree::document(&fs::read_to_string(path)?)?)
}

pub(crate) fn position(workflow: &Value, job: &str, name: &str) -> Probe<usize> {
    workflow["jobs"][job]["steps"]
        .as_array()
        .and_then(|steps| steps.iter().position(|step| step["name"] == name))
        .ok_or_else(|| format!("{job} has no step {name}").into())
}

pub(crate) fn step(workflow: &Value, job: &str, name: &str) -> Probe<Value> {
    Ok(workflow["jobs"][job]["steps"][position(workflow, job, name)?].clone())
}

pub(crate) fn insert(workflow: &mut Value, job: &str, at: usize, step: Value) -> TestResult {
    let steps = workflow["jobs"][job]["steps"].as_array_mut().ok_or("steps")?;
    steps.insert(at.min(steps.len()), step);
    Ok(())
}

pub(crate) fn insert_after(workflow: &mut Value, job: &str, name: &str, step: Value) -> TestResult {
    let at = position(workflow, job, name)? + 1;
    insert(workflow, job, at, step)
}

pub(crate) fn names(found: &[String], job: &str, step: &str) -> bool {
    found.iter().any(|line| line.starts_with(&format!("{job}: ")) && line.contains(&format!("\"{step}\"")))
}

pub(crate) fn about(found: &[String], job: &str) -> Vec<String> {
    found.iter().filter(|line| line.starts_with(&format!("{job}: "))).cloned().collect()
}
