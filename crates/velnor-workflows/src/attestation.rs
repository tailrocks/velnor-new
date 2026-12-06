// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{WorkflowsError, refuse};
use crate::plan::{Action, Body, CallTarget, Env, Job, Step};

const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];

const DOWNLOAD_INPUTS: &[&str] = &["name", "path", "pattern", "merge-multiple"];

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
    let culprit = if job.container.is_some() {
        Some("the job container".to_owned())
    } else if !job.env.is_empty() {
        Some("the job env".to_owned())
    } else if job
        .call
        .as_ref()
        .is_some_and(|call| !matches!(call.target, CallTarget::Declared(_)))
    {
        Some("the call of a workflow that this file does not declare".to_owned())
    } else {
        steps
            .iter()
            .find(|step| !step.env.is_empty() || runs_more_than_plain_commands(step))
            .map(|step| format!("step {:?}", step.name))
    };
    if let Some(culprit) = culprit {
        return refuse(format!(
            "job {} grants {}, and {culprit} is not allowed; a job with these scopes has no container, sets no env, calls only a workflow that this file declares, and runs only one simple command per step, starting with one of {PLAIN_COMMANDS:?}, and the attest action and a download-artifact step whose inputs are only name, path, pattern and merge-multiple and whose path is relative, without a .. part or an expression, because BASH_ENV, PATH or NODE_OPTIONS can make any command run repository code. Split the build and the attest into separate jobs, like the sums-family job of release.yml: the build job keeps contents: read and uploads the artifact, and the attest job holds id-token and attestations write, downloads the artifact and runs no repository code",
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
        Body::Uses(Action::DownloadArtifact) => !download_is_confined(&step.with),
        Body::Uses(Action::AttestBuildProvenance) => false,
        Body::Uses(_) => true,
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

fn download_is_confined(with: &[(String, Env)]) -> bool {
    with.iter().all(|(key, value)| {
        let key = key.to_ascii_lowercase();
        DOWNLOAD_INPUTS.contains(&key.as_str()) && (key != "path" || is_relative_path(value))
    })
}

fn is_relative_path(value: &Env) -> bool {
    matches!(
        value,
        Env::Text(path)
            if !path.starts_with(['/', '~', '\\'])
                && !path.contains(':')
                && path.split(['/', '\\']).all(|part| part != "..")
    )
}
