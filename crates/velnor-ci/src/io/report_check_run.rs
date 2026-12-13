// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use serde_json::json;

use crate::error::CiError;
use crate::escape::{command_line, stderr_line};
use crate::github::Repo;
use crate::release_family::GitHubPost;

const SUMMARY_MAX_CHARS: usize = 60_000;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

pub(super) fn judged(lane: &str) -> bool {
    match std::env::var("VELNOR_REPORT_PRODUCERS") {
        Ok(list) => list.split(',').any(|name| name == lane),
        Err(_) => true,
    }
}

pub(super) fn verdict(directory: &Path, check_run: Option<&str>) -> Result<String, CiError> {
    if check_run.is_some()
        && !env("GITHUB_TOKEN").is_empty()
        && !super::http::trusted_api(&super::api_url())
    {
        return Err(CiError::new(format!(
            "refusing to send a token to {}",
            super::api_url()
        )));
    }
    let verdict = super::report::check_directory(directory).and_then(maintained);
    match check_run {
        Some(name) => {
            publish(name, &verdict).inspect_err(|error| {
                print!(
                    "{}",
                    command_line(
                        "warning",
                        &format!("The {name} check was not published: {error}")
                    )
                );
            })?;
            Ok(match verdict {
                Ok(text) => text,
                Err(failed) => format!("{}\n", stderr_line(&failed.to_string())),
            })
        }
        None => verdict,
    }
}

fn maintained(text: String) -> Result<String, CiError> {
    match env("VELNOR_REPORT_JOB_STATUS").as_str() {
        "" | "success" => Ok(text),
        status => Err(CiError::new(format!(
            "the cache maintenance job ended with status {status}"
        ))),
    }
}

fn fenced(text: &str) -> String {
    let longest = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    let fence = "`".repeat(longest.max(2) + 1);
    format!("{fence}text\n{text}\n{fence}")
}

fn publish(name: &str, verdict: &Result<String, CiError>) -> Result<(), CiError> {
    let (conclusion, headline, text) = match verdict {
        Ok(text) => ("success", "no waste", text.clone()),
        Err(error) => ("failure", "problems found", error.to_string()),
    };
    let token = env("GITHUB_TOKEN");
    if token.is_empty() {
        print!(
            "{}",
            command_line(
                "warning",
                &format!(
                    "The {name} check was not published, because the job has no token: {headline}"
                )
            )
        );
        return Ok(());
    }
    let sha = [env("VELNOR_REPORT_HEAD_SHA"), env("GITHUB_SHA")]
        .into_iter()
        .find(|sha| !sha.is_empty())
        .ok_or_else(|| CiError::new("no commit to attach the check to"))?;
    let repo = Repo::parse(&env("GITHUB_REPOSITORY"))?;
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.starts_with("::"))
        .collect();
    let summary: String = lines.join("\n").chars().take(SUMMARY_MAX_CHARS).collect();
    let body = json!({
        "name": name,
        "head_sha": sha,
        "status": "completed",
        "conclusion": conclusion,
        "output": {"title": format!("{name}: {headline}"), "summary": fenced(&summary)},
    });
    super::http::HttpGitHub::new(super::api_url(), token, super::http::DEFAULT_TIMEOUT)
        .post(&format!("/repos/{repo}/check-runs"), &body.to_string())
        .map(drop)
}
