// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::github::{ApiJobs, GitHub, Repo, parse, run_jobs_path};

const JOB_PAGES: u32 = 5;
const JOBS_PER_PAGE: usize = 100;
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
    let mut named = false;
    for page in 1..=JOB_PAGES {
        let Ok(body) = github.get(&run_jobs_path(repo, run, page)) else {
            return false;
        };
        let Ok(jobs) = parse::<ApiJobs>(&body, "jobs") else {
            return false;
        };
        for job in jobs.jobs.iter().filter(|job| job.name == name) {
            if job.conclusion.as_deref() != Some("success") {
                return false;
            }
            named = true;
        }
        if jobs.jobs.len() < JOBS_PER_PAGE {
            return named;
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
    name: &str,
) -> bool {
    status == Some("completed") && required_job_passed(github, repo, run, name)
}

#[must_use]
pub fn measurable_conclusion(conclusion: Option<&str>) -> bool {
    matches!(conclusion, Some("success" | "failure"))
}
