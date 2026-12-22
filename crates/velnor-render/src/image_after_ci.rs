// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use velnor_model::CancelSupersededPush;

use crate::image::{ImageWorkflow, unrelated_event};
use crate::image_gate::{EXEMPTIONS_JOB, GATE_JOB};
use crate::release_steps::variables;
use crate::rules::{RenderedJob, RenderedStep, Trust};

pub(crate) fn wake_step() -> RenderedStep {
    RenderedStep {
        env: variables(&[
            ("GITHUB_TOKEN", "${{ github.token }}"),
            ("REPOSITORY", "${{ github.repository }}"),
            ("COMMIT", "${{ github.sha }}"),
        ]),
        ..RenderedStep::command(
            format!("Restart the {GATE_JOB} job that asked before CI ended"),
            "velnor-ci image wake --repo=\"$REPOSITORY\" --sha=\"$COMMIT\"".to_owned(),
            Trust::Generated,
        )
    }
}

fn gate_needs(workflow: &ImageWorkflow<'_>, jobs: &[RenderedJob]) -> Vec<String> {
    let mut needs: Vec<String> = Vec::new();
    if !workflow.pr_only_checks().is_empty() {
        needs.push(EXEMPTIONS_JOB.to_owned());
    }
    needs.extend(
        jobs.iter()
            .filter(|job| job.id.ends_with("-build"))
            .map(|job| job.id.clone()),
    );
    for build in workflow
        .images
        .iter()
        .filter(|build| build.image.pinned.is_none())
    {
        let oci = crate::image_build::job_id(build.image, "oci");
        if jobs.iter().any(|job| job.id == oci) {
            needs.push(oci);
        }
    }
    needs
}

pub(crate) fn insert_gate(
    jobs: &mut Vec<RenderedJob>,
    gate: RenderedJob,
    workflow: &ImageWorkflow<'_>,
) {
    let needs = gate_needs(workflow, jobs);
    let position = jobs
        .iter()
        .position(|job| job.id.ends_with("-publish"))
        .unwrap_or(jobs.len());
    jobs.insert(position, RenderedJob { needs, ..gate });
}

pub(crate) fn after_gate(workflow: &ImageWorkflow<'_>, succeeded: &[String]) -> String {
    if !workflow.woken() {
        return String::new();
    }
    let mut condition = "!cancelled() && ".to_owned();
    for job in succeeded {
        let _ = write!(condition, "needs.{job}.result == 'success' && ");
    }
    condition
}

pub(crate) fn push_group(workflow: &ImageWorkflow<'_>) -> &'static str {
    if workflow.woken() {
        "format('push-{0}-{1}', github.ref, github.sha)"
    } else {
        "format('push-{0}', github.ref)"
    }
}

pub(crate) fn cancel_in_progress(workflow: &ImageWorkflow<'_>) -> String {
    let pull_request = format!(
        "github.event_name == 'pull_request' && !({})",
        unrelated_event()
    );
    let superseded = if workflow.woken() {
        CancelSupersededPush::Off
    } else {
        workflow.cancel_superseded_push
    };
    match superseded {
        CancelSupersededPush::Off => format!("${{{{ {pull_request} }}}}"),
        CancelSupersededPush::On => format!(
            "${{{{ {pull_request} || github.event_name == 'push' && github.run_attempt == 1 && github.ref == format('refs/heads/{{0}}', github.event.repository.default_branch) }}}}"
        ),
    }
}
