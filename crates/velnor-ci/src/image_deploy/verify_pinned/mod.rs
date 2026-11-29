// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

pub use crate::cli_image::ImageVerifyPinnedArgs;
use crate::error::CiError;
use crate::github::{GitHub, Repo, parse, repo_path};

mod archive;
mod stage;
pub use archive::binary;
pub use stage::stage;

const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;

pub fn verify(
    github: &dyn GitHub,
    args: &ImageVerifyPinnedArgs,
    download: impl FnOnce(u64) -> Result<Vec<u8>, CiError>,
) -> Result<(), CiError> {
    let size = evidence(github, args)?;
    let archive = download(size)?;
    stage(args, &archive, size)
}

fn refuse(what: &str) -> CiError {
    CiError::new(format!("pinned image verification refused: {what}"))
}
fn json(github: &dyn GitHub, path: &str) -> Result<Value, CiError> {
    parse(&github.get(path)?, "GitHub evidence")
}
fn sha(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn valid_inputs(args: &ImageVerifyPinnedArgs) -> Result<(), CiError> {
    if !sha(&args.source_sha, 40)
        || !sha(&args.checkout_sha, 40)
        || !sha(&args.tree_sha, 40)
        || !sha(&args.archive_sha256, 64)
        || !sha(&args.binary_sha256, 64)
        || args.repo.split('/').count() != 2
        || args
            .repo
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
        || !args
            .repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
        || args.binary.is_empty()
        || args.binary == "."
        || args.binary == ".."
        || !args
            .binary
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || [
            args.image_run_id,
            args.ci_run_id,
            args.artifact_id,
            args.pull_request,
        ]
        .contains(&0)
        || args.image_attempt != 1
        || args.ci_attempt == 0
        || [
            &args.image_workflow,
            &args.ci_workflow,
            &args.image_build_job,
            &args.image_check_job,
            &args.required_job,
            &args.artifact_name,
        ]
        .iter()
        .any(|v| v.is_empty())
        || args.image_build_job == args.image_check_job
        || args.image_run_id == args.ci_run_id
    {
        return Err(refuse("invalid fixed evidence"));
    }
    Ok(())
}

pub fn evidence(github: &dyn GitHub, args: &ImageVerifyPinnedArgs) -> Result<u64, CiError> {
    valid_inputs(args)?;
    let repo = Repo::parse(&args.repo)?;
    let repository = json(github, &repo_path(&repo))?;
    let id = repository["id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or_else(|| refuse("repository identity is missing"))?;
    let pr = json(
        github,
        &format!("/repos/{repo}/pulls/{}", args.pull_request),
    )?;
    if pr["number"].as_u64() != Some(args.pull_request)
        || pr["merged_at"].as_str().is_none()
        || pr["merge_commit_sha"] != args.source_sha
        || pr["head"]["sha"] != args.source_sha
        || pr["head"]["repo"]["id"].as_u64() != Some(id)
        || pr["base"]["repo"]["id"].as_u64() != Some(id)
    {
        return Err(refuse("merged pull request does not match the source"));
    }
    let commit = json(
        github,
        &format!("/repos/{repo}/commits/{}", args.checkout_sha),
    )?;
    let source = json(
        github,
        &format!("/repos/{repo}/commits/{}", args.source_sha),
    )?;
    let parents = commit["parents"]
        .as_array()
        .ok_or_else(|| refuse("checkout parents are missing"))?;
    if commit["sha"] != args.checkout_sha
        || source["sha"] != args.source_sha
        || commit["commit"]["tree"]["sha"] != args.tree_sha
        || source["commit"]["tree"]["sha"] != args.tree_sha
        || parents.len() != 2
        || parents[0]["sha"] != pr["base"]["sha"]
        || parents[1]["sha"] != args.source_sha
    {
        return Err(refuse(
            "checkout does not bind the pull request and source tree",
        ));
    }
    run(
        github,
        &repo,
        id,
        Run {
            id: args.image_run_id,
            attempt: args.image_attempt,
            workflow: &args.image_workflow,
            head: &args.source_sha,
            names: &[&args.image_build_job, &args.image_check_job],
        },
    )?;
    run(
        github,
        &repo,
        id,
        Run {
            id: args.ci_run_id,
            attempt: args.ci_attempt,
            workflow: &args.ci_workflow,
            head: &args.source_sha,
            names: &[&args.required_job],
        },
    )?;
    let artifact = json(
        github,
        &format!("/repos/{repo}/actions/artifacts/{}", args.artifact_id),
    )?;
    let size = artifact["size_in_bytes"]
        .as_u64()
        .filter(|size| *size > 0 && *size <= MAX_ARCHIVE)
        .ok_or_else(|| refuse("artifact size is invalid"))?;
    if artifact["id"].as_u64() != Some(args.artifact_id)
        || artifact["name"] != args.artifact_name
        || artifact["expired"] != false
        || artifact["digest"].as_str() != Some(format!("sha256:{}", args.archive_sha256).as_str())
        || artifact["workflow_run"]["id"].as_u64() != Some(args.image_run_id)
        || artifact["workflow_run"]["repository_id"].as_u64() != Some(id)
        || artifact["workflow_run"]["head_repository_id"].as_u64() != Some(id)
        || artifact["workflow_run"]["head_sha"] != args.source_sha
    {
        return Err(refuse("artifact identity or digest does not match"));
    }
    Ok(size)
}

struct Run<'a> {
    id: u64,
    attempt: u32,
    workflow: &'a str,
    head: &'a str,
    names: &'a [&'a String],
}

fn run(
    github: &dyn GitHub,
    repo: &Repo,
    repository_id: u64,
    input: Run<'_>,
) -> Result<(), CiError> {
    let Run {
        id,
        attempt,
        workflow,
        head,
        names,
    } = input;
    let run = json(github, &format!("/repos/{repo}/actions/runs/{id}"))?;
    if run["id"].as_u64() != Some(id)
        || run["run_attempt"].as_u64() != Some(u64::from(attempt))
        || run["repository"]["id"].as_u64() != Some(repository_id)
        || run["head_repository"]["id"].as_u64() != Some(repository_id)
        || run["event"] != "pull_request"
        || run["head_sha"] != head
        || run["path"] != workflow
        || run["status"] != "completed"
        || run["conclusion"] != "success"
    {
        return Err(refuse("workflow run identity or conclusion does not match"));
    }
    jobs(github, repo, id, attempt, names)
}

fn jobs(
    github: &dyn GitHub,
    repo: &Repo,
    run: u64,
    attempt: u32,
    names: &[&String],
) -> Result<(), CiError> {
    let mut counts = vec![0_usize; names.len()];
    let mut total = None;
    let mut seen = 0_u64;
    for page in 1..=100 {
        let response = json(
            github,
            &format!(
                "/repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs?per_page=100&page={page}"
            ),
        )?;
        let count = response["total_count"]
            .as_u64()
            .ok_or_else(|| refuse("job count is missing"))?;
        if total.is_some_and(|old| old != count) {
            return Err(refuse("job listing changed"));
        }
        total = Some(count);
        let jobs = response["jobs"]
            .as_array()
            .ok_or_else(|| refuse("jobs are missing"))?;
        for job in jobs {
            for (index, name) in names.iter().enumerate() {
                if job["name"] == name.as_str() {
                    if job["status"] != "completed" || job["conclusion"] != "success" {
                        return Err(refuse("required job did not succeed"));
                    }
                    counts[index] += 1;
                }
            }
        }
        seen += jobs.len() as u64;
        if seen == count {
            return if counts.iter().all(|count| *count == 1) {
                Ok(())
            } else {
                Err(refuse("required job is absent or ambiguous"))
            };
        }
        if jobs.is_empty() || seen > count {
            return Err(refuse("job listing is incomplete"));
        }
    }
    Err(refuse("too many job pages"))
}
