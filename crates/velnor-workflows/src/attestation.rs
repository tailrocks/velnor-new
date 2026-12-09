// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{WorkflowsError, refuse};
use crate::plan::{Action, Body, CallTarget, Env, Job, Step};

const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];
const OIDC_PROBE: &str = "test -n \"$ACTIONS_ID_TOKEN_REQUEST_URL\"";

pub(crate) fn provenance_job_is_confined(
    job: &Job,
    trusted_pool: bool,
) -> Result<(), WorkflowsError> {
    let grants: Vec<String> = job
        .permissions
        .iter()
        .filter(|(scope, level)| level == "write" && PROVENANCE_SCOPES.contains(&scope.as_str()))
        .map(|(scope, _)| format!("{scope}: write"))
        .collect();
    if grants.is_empty() || is_oidc_probe(job) {
        return Ok(());
    }
    let culprit = if job.call.is_none() && (trusted_pool || !job.hosted) {
        Some("a runner that is not GitHub-hosted".to_owned())
    } else if job.helper {
        Some("helper = true".to_owned())
    } else if !job.services.is_empty() {
        Some("a service".to_owned())
    } else if job.container.is_some() {
        Some("a container".to_owned())
    } else if !job.env.is_empty() {
        Some("the job env".to_owned())
    } else if job
        .call
        .as_ref()
        .is_some_and(|call| !matches!(call.target, CallTarget::Declared(_)))
    {
        Some("the call of a workflow that this file does not declare".to_owned())
    } else {
        job.steps
            .iter()
            .find(|step| !is_confined(step))
            .map(|step| format!("step {:?}", step.name))
    };
    if let Some(culprit) = culprit {
        return refuse(format!(
            "job {} grants {} and has {culprit}; a job with these scopes runs on a GitHub-hosted runner with no helper, service, container or env, calls only a workflow that this file declares, has no run step, and has only download-artifact steps (an exact name and a path, both with plain values, and no pattern or merge-multiple) and attest steps. Split the build and the attest into separate jobs, like the sums-family job of release.yml: the build job keeps contents: read and uploads the artifact, and the attest job holds id-token and attestations write, downloads the artifact and runs no repository code",
            job.id,
            grants.join(" and "),
        ));
    }
    Ok(())
}

fn is_oidc_probe(job: &Job) -> bool {
    job.call.is_none()
        && !job.helper
        && job.services.is_empty()
        && job.container.is_none()
        && job.env.is_empty()
        && matches!(
            job.steps.as_slice(),
            [step] if step.env.is_empty()
                && step.with.is_empty()
                && matches!(&step.body, Body::Run(run) if run == OIDC_PROBE)
        )
}

fn is_confined(step: &Step) -> bool {
    step.env.is_empty()
        && match &step.body {
            Body::Uses(Action::DownloadArtifact) => {
                step.with.iter().all(download_input)
                    && ["name", "path"].iter().all(|required| {
                        step.with
                            .iter()
                            .any(|(key, _)| key.eq_ignore_ascii_case(required))
                    })
            }
            Body::Uses(Action::AttestBuildProvenance) => true,
            Body::Run(_) | Body::Local(_) | Body::Helper(_) | Body::Uses(_) => false,
        }
}

fn download_input((key, value): &(String, Env)) -> bool {
    let Env::Text(text) = value else {
        return false;
    };
    match key.to_ascii_lowercase().as_str() {
        "path" => text.split('/').all(is_plain_part),
        "name" => is_plain_part(text),
        _ => false,
    }
}

fn is_plain_part(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && part.bytes().all(is_plain)
}

fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}
