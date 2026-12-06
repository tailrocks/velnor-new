// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{WorkflowsError, refuse};
use crate::plan::{Action, Body, Job, Step};

const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];

const PLAIN_COMMANDS: &[&str] = &[
    "test",
    "[",
    "true",
    "false",
    "echo",
    "printf",
    "ls",
    "cat",
    "sha256sum",
    "sha512sum",
    "shasum",
];

pub(crate) fn provenance_job_runs_only_plain_commands(
    job: &Job,
    steps: &[Step],
) -> Result<(), WorkflowsError> {
    let grants: Vec<String> = job
        .permissions
        .iter()
        .filter(|(scope, level)| level == "write" && PROVENANCE_SCOPES.contains(&scope.as_str()))
        .map(|(scope, _)| format!("{scope}: write"))
        .collect();
    if grants.is_empty() {
        return Ok(());
    }
    let culprit = if job.env.is_empty() {
        steps
            .iter()
            .find(|step| !step.env.is_empty() || runs_more_than_plain_commands(step))
            .map(|step| format!("step {:?}", step.name))
    } else {
        Some("the job env".to_owned())
    };
    if let Some(culprit) = culprit {
        return refuse(format!(
            "job {} grants {}, and {culprit} sets env, runs more than plain commands or uses another action; a job with these scopes sets no env and runs only one simple command per step, starting with one of {PLAIN_COMMANDS:?}, and the checkout, upload-artifact, download-artifact and attest actions, because BASH_ENV, PATH or NODE_OPTIONS can make any command run repository code. Split the build and the attest into separate jobs, like the sums-family job of release.yml: the build job keeps contents: read and uploads the artifact, and the attest job holds id-token and attestations write, downloads the artifact and runs no repository code",
            job.id,
            grants.join(" and "),
        ));
    }
    Ok(())
}

fn runs_more_than_plain_commands(step: &Step) -> bool {
    match &step.body {
        Body::Run(run) => !is_plain_command(run),
        Body::Local(_) | Body::Helper(_) => true,
        Body::Uses(action) => !matches!(
            action,
            Action::Checkout
                | Action::UploadArtifact
                | Action::DownloadArtifact
                | Action::AttestBuildProvenance
        ),
    }
}

fn is_plain_command(run: &str) -> bool {
    !run.contains([
        '\n', '\r', '`', ';', '&', '|', '<', '>', '(', ')', '{', '}', '\\',
    ]) && run
        .split_whitespace()
        .next()
        .is_some_and(|word| PLAIN_COMMANDS.contains(&word))
}
