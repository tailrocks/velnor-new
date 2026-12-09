// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) const WRITE_VIOLATION: &str = "runs repository code in a job that holds a write permission";

pub(crate) fn write_job_violations(_workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(Vec::new())
}

pub(crate) fn credential_env_violations(_workflow: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(Vec::new())
}

pub(crate) fn job_envs() -> Vec<(&'static str, &'static str)> {
    include_str!("../data/job-trust/job_envs.txt")
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .collect()
}
