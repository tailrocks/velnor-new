// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::error::CiError;
use crate::github::{Repo, encode, parse};

const APP: &str = "github-actions";

#[derive(Debug, Deserialize)]
struct Listing {
    total_count: usize,
    check_runs: Vec<Check>,
}

#[derive(Debug, Deserialize)]
struct Check {
    id: u64,
    status: String,
    conclusion: Option<String>,
    completed_at: Option<String>,
    html_url: Option<String>,
    app: Option<Application>,
}

#[derive(Debug, Deserialize)]
struct Application {
    slug: Option<String>,
}

impl Check {
    fn url(&self) -> &str {
        self.html_url.as_deref().unwrap_or_default()
    }

    fn published_by_actions(&self) -> bool {
        self.app
            .as_ref()
            .and_then(|app| app.slug.as_deref())
            .is_some_and(|slug| slug == APP)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Carry {
    Success(String),
    Running(String),
}

#[must_use]
pub fn check_runs_path(repo: &Repo, sha: &str, check: &str) -> String {
    format!(
        "/repos/{repo}/commits/{}/check-runs?check_name={}&filter=all&per_page=100",
        encode(sha),
        encode(check)
    )
}

pub fn judge(body: &str, check: &str, run_id: &str) -> Result<Carry, CiError> {
    let listing: Listing = parse(body, "check runs")?;
    if listing.total_count > listing.check_runs.len() {
        return Err(CiError::new(format!(
            "this commit has {} {check} checks and one page lists {}, so the newest cannot be told; push a new commit",
            listing.total_count,
            listing.check_runs.len()
        )));
    }
    let here = format!("/actions/runs/{run_id}/");
    let own: Vec<u64> = listing
        .check_runs
        .iter()
        .filter(|run| run.url().contains(&here))
        .map(|run| run.id)
        .collect();
    let before = own.iter().copied().max().unwrap_or(u64::MAX);
    let others: Vec<&Check> = listing
        .check_runs
        .iter()
        .filter(|run| run.published_by_actions() && !own.contains(&run.id))
        .collect();
    if let Some(running) = others
        .iter()
        .find(|run| run.status != "completed" && run.id < before)
    {
        return Ok(Carry::Running(running.url().to_owned()));
    }
    let newest = others
        .iter()
        .filter(|run| run.status == "completed")
        .max_by_key(|run| (run.completed_at.as_deref().unwrap_or_default(), run.id))
        .ok_or_else(|| {
            CiError::new(format!(
                "no finished {check} check on this commit yet; add the ci:run label to start a run"
            ))
        })?;
    let conclusion = newest.conclusion.as_deref().unwrap_or("none");
    if conclusion == "success" {
        Ok(Carry::Success(format!(
            "velnor: the newest finished {check} check of this commit succeeded: {}\n",
            newest.url()
        )))
    } else {
        Err(CiError::new(format!(
            "the newest finished {check} check of this commit is {conclusion}: {}",
            newest.url()
        )))
    }
}
