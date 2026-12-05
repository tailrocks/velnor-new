// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::github::{ApiJobs, GitHub, Repo, parse, run_jobs_path};

const JOB_PAGES: u32 = 5;
const DEFAULT_REQUIRED_CHECK: &str = "Required";

#[must_use]
pub fn required_check_name() -> String {
    std::env::var("VELNOR_REQUIRED_CHECK")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| DEFAULT_REQUIRED_CHECK.to_owned())
}

#[must_use]
pub fn required_job_passed(github: &dyn GitHub, repo: &Repo, run: u64, name: &str) -> bool {
    for page in 1..=JOB_PAGES {
        let Ok(body) = github.get(&run_jobs_path(repo, run, page)) else {
            return false;
        };
        let Ok(jobs) = parse::<ApiJobs>(&body, "jobs") else {
            return false;
        };
        if jobs
            .jobs
            .iter()
            .any(|job| job.name == name && job.conclusion.as_deref() == Some("success"))
        {
            return true;
        }
        if jobs.jobs.len() < 100 {
            return false;
        }
    }
    false
}

#[must_use]
pub fn run_passed(
    github: &dyn GitHub,
    repo: &Repo,
    run: u64,
    status: Option<&str>,
    conclusion: Option<&str>,
    name: &str,
) -> bool {
    if status != Some("completed") {
        return false;
    }
    match conclusion {
        Some("success") => true,
        Some("failure") => required_job_passed(github, repo, run, name),
        _ => false,
    }
}
