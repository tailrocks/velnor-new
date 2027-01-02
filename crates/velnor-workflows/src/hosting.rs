// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::looks_github_hosted;

use crate::check::{Context, runner_label_of};
use crate::error::{WorkflowsError, refuse};
use crate::matrix_runner::MatrixRunner;
use crate::matrix_runner::matrix_runner;
use crate::plan::{Matrix, Workflow};
use crate::raw::RawJob;

/// Whether `label` is open to pull requests from forks. Only `hosted = true` opens it.
/// An undeclared label is self-hosted and fenced, except that one spelled like a
/// GitHub-hosted label is refused, so the repository has to say which it is.
pub(crate) fn resolve(
    owner: &str,
    label: &str,
    declared: Option<bool>,
) -> Result<bool, WorkflowsError> {
    match declared {
        Some(true) if velnor_model::HostedRunners::is_self_hosted_scale_set(label) => {
            refuse(format!(
                "runner {label} of {owner} is a self-hosted scale-set label, so `hosted = true` is refused: a job on it runs on the node-shared pool and is never open to fork pull requests; remove `hosted = true` (or use `hosted = false`), or keep `hosted = true` only on a GitHub-hosted label such as ubuntu-26.04 for confined provenance jobs"
            ))
        }
        Some(hosted) => Ok(hosted),
        None if looks_github_hosted(label) => refuse(format!(
            "runner {label} of {owner} looks GitHub-hosted; declare `hosted = true` (open to fork pull requests) or `hosted = false` (fenced)"
        )),
        None => Ok(false),
    }
}

/// Where one job runs: a fixed label, or the axis of its matrix.
pub(crate) struct Chosen {
    pub(crate) runner: Option<String>,
    pub(crate) matrix_runner: Option<MatrixRunner>,
    pub(crate) hosted: bool,
}

/// The runner of one job and whether it is open to fork pull requests: its own `runner` and
/// `hosted`, the workflow's, or, for `runner = "${{ matrix.<axis> }}"`, `runner_labels`.
pub(crate) fn of_job(
    ctx: &Context<'_>,
    id: &str,
    raw: &RawJob,
    matrix: Option<&Matrix>,
) -> Result<Chosen, WorkflowsError> {
    if let Some(expression) = raw
        .runner
        .as_deref()
        .filter(|runner| runner.contains(['$', '{']))
    {
        let runner = matrix_runner(id, expression, raw, matrix, ctx.runners)?;
        let hosted = runner.labels.iter().all(|(_, hosted)| *hosted);
        return Ok(Chosen {
            runner: None,
            matrix_runner: Some(runner),
            hosted,
        });
    }
    if !raw.runner_labels.is_empty() {
        return refuse(format!(
            "job {id} sets runner_labels without a runner of the form ${{{{ matrix.<axis> }}}}"
        ));
    }
    let runner = raw
        .runner
        .as_deref()
        .map(|label| runner_label_of(ctx.file, label, ctx.runners))
        .transpose()?;
    let hosted = fixed(ctx, id, runner.as_deref(), raw.hosted)?;
    Ok(Chosen {
        runner,
        matrix_runner: None,
        hosted,
    })
}

fn fixed(
    ctx: &Context<'_>,
    id: &str,
    runner: Option<&str>,
    declared: Option<bool>,
) -> Result<bool, WorkflowsError> {
    match runner {
        None if declared.is_some() => refuse(format!("job {id} sets hosted without runner")),
        None => Ok(ctx.hosted),
        Some(label) if declared.is_none() && label.eq_ignore_ascii_case(ctx.runner) => {
            Ok(ctx.hosted)
        }
        Some(label) => resolve(&format!("job {id}"), label, declared),
    }
}

pub(crate) fn require_no_hosted_runner(workflow: &Workflow) -> Result<(), WorkflowsError> {
    let hosted_job = workflow.jobs.iter().find(|job| {
        job.hosted
            || job
                .matrix_runner
                .iter()
                .flat_map(|matrix| &matrix.labels)
                .any(|(_, hosted)| *hosted)
    });
    let owner = match hosted_job {
        Some(job) => format!("job {}", job.id),
        None if workflow.hosted => "the runner".to_owned(),
        None => return Ok(()),
    };
    refuse(format!(
        "self_hosted_only = true in rust-ci.toml refuses `hosted = true`, but {owner} of the workflow {} is hosted: name a self-hosted `runner` and remove `hosted = true` and `[[workflow.case]]`",
        workflow.file
    ))
}

impl crate::plan::WorkflowsPlan {
    #[must_use]
    pub fn self_hosted_labels(&self) -> Vec<&str> {
        let mut labels = Vec::new();
        for workflow in &self.workflows {
            if !workflow.hosted {
                labels.push(workflow.runner.as_str());
            }
            for job in &workflow.jobs {
                if let (Some(runner), false) = (job.runner.as_deref(), job.hosted) {
                    labels.push(runner);
                }
                labels.extend(
                    job.matrix_runner
                        .iter()
                        .flat_map(|matrix| &matrix.labels)
                        .filter(|(_, hosted)| !hosted)
                        .map(|(label, _)| label.as_str()),
                );
            }
        }
        labels
    }
}
