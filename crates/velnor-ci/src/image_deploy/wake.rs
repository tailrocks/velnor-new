// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use crate::error::CiError;
use crate::github::{
    ApiRepo, ApiRunJob, ApiWorkflowRun, Repo, parse, repo_path, run_jobs_path, run_path, runs_path,
};
use crate::image_deploy::gate::Clock;
use crate::job_pages::{JobPages, list_jobs};
use crate::release_family::GitHubPost;

const IMAGE_WORKFLOW: &str = ".github/workflows/image.yml";
const GATE_JOB: &str = "image-gate";
const LONGEST_WAIT: Duration = Duration::from_mins(5);
const PAUSE: Duration = Duration::from_secs(20);
const PER_PAGE: usize = 100;

#[derive(serde::Deserialize)]
struct Runs {
    workflow_runs: Vec<ApiWorkflowRun>,
}

fn image_run(
    github: &dyn GitHubPost,
    repo: &Repo,
    sha: &str,
) -> Result<Option<ApiWorkflowRun>, CiError> {
    let ApiRepo { id, default_branch } = parse(&github.get(&repo_path(repo))?, "repository")?;
    let mut newest: Option<ApiWorkflowRun> = None;
    for page in 1.. {
        let listed: Runs = parse(&github.get(&runs_path(repo, sha, page))?, "workflow runs")?;
        let count = listed.workflow_runs.len();
        let own = listed.workflow_runs.into_iter().filter(|run| {
            run.event == "push"
                && run.head_sha == sha
                && run.head_branch.as_deref() == Some(default_branch.as_str())
                && run
                    .head_repository
                    .as_ref()
                    .is_some_and(|head| head.id == id)
                && run.path.as_deref().and_then(|path| path.split('@').next())
                    == Some(IMAGE_WORKFLOW)
        });
        newest = own.chain(newest).max_by_key(|run| run.id);
        if count < PER_PAGE {
            break;
        }
    }
    Ok(newest)
}

enum Next {
    Nothing(String),
    Wait { gate_asking: bool },
    Restart,
}

fn next(run: &ApiWorkflowRun, jobs: &[ApiRunJob]) -> Result<Next, CiError> {
    let ended = run.status == "completed";
    let Some(gate) = jobs.iter().find(|job| job.name == GATE_JOB) else {
        return Ok(Next::Nothing(if ended {
            "the run ended without a gate job".to_owned()
        } else {
            "the gate has not asked yet and will see the green check".to_owned()
        }));
    };
    let conclusion = gate.conclusion.as_deref();
    if conclusion == Some("success") || conclusion == Some("skipped") {
        return Ok(Next::Nothing(format!(
            "the gate concluded {}",
            conclusion.unwrap_or_default()
        )));
    }
    if gate.status != "completed" && gate.status != "in_progress" && !ended {
        return Ok(Next::Nothing(
            "the gate has not asked yet and will see the green check".to_owned(),
        ));
    }
    if !ended {
        return Ok(Next::Wait {
            gate_asking: gate.status == "in_progress",
        });
    }
    if conclusion != Some("failure") {
        return Ok(Next::Nothing(format!(
            "the gate ended {}, not in a failure",
            conclusion.unwrap_or("without a result")
        )));
    }
    let others: Vec<&str> = jobs
        .iter()
        .filter(|job| {
            job.name != GATE_JOB
                && !matches!(job.conclusion.as_deref(), Some("success" | "skipped"))
        })
        .map(|job| job.name.as_str())
        .collect();
    if others.is_empty() {
        Ok(Next::Restart)
    } else {
        Err(CiError::new(format!(
            "run {} is not restarted, because more than the gate did not succeed: {}",
            run.id,
            others.join(", ")
        )))
    }
}

pub fn wake(
    github: &dyn GitHubPost,
    repo: &Repo,
    sha: &str,
    clock: &Clock<'_>,
) -> Result<String, CiError> {
    let Some(mut run) = image_run(github, repo, sha)? else {
        return Ok(format!(
            "commit {sha} has no image run on the default branch; nothing to restart\n"
        ));
    };
    let started = (clock.now)();
    loop {
        let jobs = list_jobs::<ApiRunJob>(github, run.id, JobPages::All, |page| {
            run_jobs_path(repo, run.id, page)
        })?;
        match next(&run, &jobs)? {
            Next::Nothing(why) => return Ok(format!("run {}: {why}\n", run.id)),
            Next::Restart => {
                github.post(
                    &format!("{}/rerun-failed-jobs", run_path(repo, run.id)),
                    "{}",
                )?;
                return Ok(format!(
                    "run {}: restarted the gate of commit {sha}\n",
                    run.id
                ));
            }
            Next::Wait { gate_asking } => {
                if (clock.now)().saturating_sub(started) >= LONGEST_WAIT {
                    if gate_asking {
                        return Ok(format!(
                            "run {}: the gate is waiting for the other required checks itself\n",
                            run.id
                        ));
                    }
                    return Err(CiError::new(format!(
                        "run {} did not end within {} seconds; re-run its failed jobs when it has",
                        run.id,
                        LONGEST_WAIT.as_secs()
                    )));
                }
                (clock.sleep)(PAUSE);
                run = parse(&github.get(&run_path(repo, run.id))?, "workflow run")?;
            }
        }
    }
}
