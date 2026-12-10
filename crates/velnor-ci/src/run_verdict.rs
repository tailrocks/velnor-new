// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::BUDGET_JOB_NAME;

use crate::github::{ApiJob, GitHub, Repo, run_jobs_path};
use crate::job_pages::{JobPages, list_jobs};

const DEFAULT_REQUIRED_CHECK: &str = "Required";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredCheck(String);

impl RequiredCheck {
    #[must_use]
    pub fn named(value: Option<&str>) -> Self {
        Self(
            value
                .filter(|name| !name.is_empty())
                .unwrap_or(DEFAULT_REQUIRED_CHECK)
                .to_owned(),
        )
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[must_use]
pub fn latest_jobs(github: &dyn GitHub, repo: &Repo, run: u64) -> Option<Vec<ApiJob>> {
    list_jobs(github, run, JobPages::Verdict, |page| {
        run_jobs_path(repo, run, page)
    })
    .ok()
}

#[must_use]
pub fn required_passed(jobs: &[ApiJob], required: &RequiredCheck) -> bool {
    let named: Vec<&ApiJob> = jobs
        .iter()
        .filter(|job| job.name == required.as_str())
        .collect();
    !named.is_empty()
        && named
            .iter()
            .all(|job| job.conclusion.as_deref() == Some("success"))
}

#[must_use]
pub fn is_budget_job(name: &str) -> bool {
    name.strip_prefix(BUDGET_JOB_NAME)
        .is_some_and(|rest| rest.is_empty() || (rest.starts_with(" (") && rest.ends_with(')')))
}

#[must_use]
pub fn budget_job_breached(jobs: &[ApiJob]) -> bool {
    jobs.iter()
        .any(|job| is_budget_job(&job.name) && job.conclusion.as_deref() == Some("failure"))
}

#[must_use]
pub fn required_job_passed(
    github: &dyn GitHub,
    repo: &Repo,
    run: u64,
    required: &RequiredCheck,
) -> bool {
    latest_jobs(github, repo, run).is_some_and(|jobs| required_passed(&jobs, required))
}

#[must_use]
pub fn run_passed(
    github: &dyn GitHub,
    repo: &Repo,
    run: u64,
    status: Option<&str>,
    required: &RequiredCheck,
) -> bool {
    status == Some("completed") && required_job_passed(github, repo, run, required)
}

#[must_use]
pub fn run_sampleable(
    github: &dyn GitHub,
    repo: &Repo,
    run: u64,
    status: Option<&str>,
    required: &RequiredCheck,
) -> bool {
    status == Some("completed")
        && latest_jobs(github, repo, run)
            .is_some_and(|jobs| required_passed(&jobs, required) && !budget_job_breached(&jobs))
}

#[must_use]
pub fn measurable_conclusion(conclusion: Option<&str>) -> bool {
    matches!(conclusion, Some("success" | "failure"))
}
