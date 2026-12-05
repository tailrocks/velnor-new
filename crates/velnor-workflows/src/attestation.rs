// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{WorkflowsError, refuse};
use crate::helper_call::calls_velnor_ci;
use crate::job_limits::runs_script;
use crate::plan::{Action, Body, Step};
use crate::wrappers::{Invoked, invoked};

const PROVENANCE_SCOPES: &[&str] = &["id-token", "attestations"];

pub(crate) fn provenance_job_runs_no_repository_code(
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
    if let Some(step) = steps.iter().find(|step| runs_repository_code(step)) {
        return refuse(format!(
            "job {job} grants {} and runs repository code in step {:?}; split the build and the attest into separate jobs, like the sums-family job of release.yml: the build job keeps contents: read and uploads the artifact, and the attest job holds id-token and attestations write, downloads the artifact and runs no repository code",
            grants.join(" and "),
            step.name,
        ));
    }
    Ok(())
}

fn runs_repository_code(step: &Step) -> bool {
    match &step.body {
        Body::Run(run) => runs_script(run) || runs_cargo(run) || calls_velnor_ci(run),
        Body::Local(_) | Body::Helper(_) | Body::Uses(Action::Mise) => true,
        Body::Uses(_) => false,
    }
}

fn runs_cargo(run: &str) -> bool {
    invoked(run).iter().any(|call| match call {
        Invoked::Command(words) => words
            .first()
            .is_some_and(|word| word.rsplit('/').next() == Some("cargo")),
        Invoked::Opaque(_) => false,
    })
}
