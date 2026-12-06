// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use serde_json::json;

use crate::error::CiError;
use crate::github::{GitHubWrite, Repo, parse};
use crate::release_family::GitHubPost;
use crate::runner_drift::Drift;

const PAGE: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filed {
    Nothing,
    Opened(u64),
    Updated(u64),
}

#[derive(Deserialize)]
struct Issue {
    number: u64,
    title: String,
    #[serde(default)]
    pull_request: Option<serde_json::Value>,
}

fn title(latest: &str) -> String {
    format!("velnor-runner protocol behind actions/runner v{latest}")
}

fn body(reported: &str, latest: &str) -> String {
    format!(
        "velnor-runner reports actions/runner protocol v{reported}, and v{latest} is the latest release.\n\nCompare: https://github.com/actions/runner/compare/v{reported}...v{latest}\nRelease: https://github.com/actions/runner/releases/tag/v{latest}\n"
    )
}

fn oldest_open(
    github: &impl GitHubWrite,
    repo: &Repo,
    wanted: &str,
) -> Result<Option<u64>, CiError> {
    let mut oldest: Option<u64> = None;
    for page in 1.. {
        let rows: Vec<Issue> = parse(
            &github.get(&format!(
                "/repos/{repo}/issues?state=open&per_page={PAGE}&page={page}"
            ))?,
            "open issues",
        )?;
        let full = rows.len() == PAGE;
        oldest = rows
            .iter()
            .filter(|issue| issue.pull_request.is_none() && issue.title == wanted)
            .map(|issue| issue.number)
            .chain(oldest)
            .min();
        if !full {
            break;
        }
    }
    Ok(oldest)
}

#[derive(Deserialize)]
struct Created {
    number: u64,
}

pub fn file_bug(
    github: &(impl GitHubWrite + GitHubPost),
    repo: &Repo,
    drift: &Drift,
) -> Result<Filed, CiError> {
    let Drift::Behind { reported, latest } = drift else {
        return Ok(Filed::Nothing);
    };
    let wanted = title(latest);
    let text = body(reported, latest);
    if let Some(number) = oldest_open(github, repo, &wanted)? {
        github.patch(
            &format!("/repos/{repo}/issues/{number}"),
            &json!({ "body": text }).to_string(),
        )?;
        return Ok(Filed::Updated(number));
    }
    let created: Created = parse(
        &github.post(
            &format!("/repos/{repo}/issues"),
            &json!({ "title": wanted, "body": text, "type": "Bug" }).to_string(),
        )?,
        "created issue",
    )?;
    Ok(Filed::Opened(created.number))
}
