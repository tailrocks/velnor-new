// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{WorkflowsError, refuse};
use crate::plan::{Action, Body, Step};
use crate::wrappers::{Invoked, invoked};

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
    job: &str,
    steps: &[Step],
    permissions: &[(String, String)],
) -> Result<(), WorkflowsError> {
    let grants: Vec<String> = permissions
        .iter()
        .filter(|(scope, level)| level == "write" && PROVENANCE_SCOPES.contains(&scope.as_str()))
        .map(|(scope, _)| format!("{scope}: write"))
        .collect();
    if grants.is_empty() {
        return Ok(());
    }
    if let Some(step) = steps
        .iter()
        .find(|step| runs_more_than_plain_commands(step))
    {
        return refuse(format!(
            "job {job} grants {} and runs more than plain commands in step {:?}; a job with these scopes runs only {PLAIN_COMMANDS:?} and the attest and download actions, so split the build and the attest into separate jobs, like the sums-family job of release.yml: the build job keeps contents: read and uploads the artifact, and the attest job holds id-token and attestations write, downloads the artifact and runs no repository code",
            grants.join(" and "),
            step.name,
        ));
    }
    Ok(())
}

fn runs_more_than_plain_commands(step: &Step) -> bool {
    match &step.body {
        Body::Run(run) => invoked(run).iter().any(|call| match call {
            Invoked::Command(words) => words
                .first()
                .is_none_or(|word| !PLAIN_COMMANDS.contains(&word.as_str())),
            Invoked::Opaque(_) => true,
        }),
        Body::Local(_) | Body::Helper(_) | Body::Uses(Action::Mise) => true,
        Body::Uses(_) => false,
    }
}
