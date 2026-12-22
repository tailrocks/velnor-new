// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use velnor_model::WORKFLOW_NAME;

use crate::helper_integrity::{defaults, secure_with};
use crate::image::{IMAGE_WAKE_WORKFLOW_PATH, ImageWorkflow};
use crate::image_boundary::check_oci_image_boundary;
use crate::image_gate::{EXEMPTIONS_JOB, GATE_JOB};
use crate::install_steps::install_helper;
use crate::release_steps::{expression, permissions, variables};
use crate::rules::{
    RenderedConcurrency, RenderedJob, RenderedStep, RenderedWorkflow, RuleViolation, Trust,
    check_rules,
};
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};
use crate::{GENERATED_HEADER, MAX_WORKFLOW_BYTES, seal};

const WAKE_JOB: &str = "image-wake";
const WAKE_TIMEOUT_MINUTES: u16 = 30;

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

fn same_repository_push_that_passed(workflow: &ImageWorkflow<'_>) -> String {
    format!(
        "github.event.workflow_run.conclusion == 'success' && github.event.workflow_run.event == 'push' && github.event.workflow_run.head_branch == '{}' && github.event.workflow_run.head_repository.id == github.event.repository.id && github.repository == '{}'",
        workflow.branch, workflow.repository
    )
}

pub(crate) fn wake_job(
    workflow: &ImageWorkflow<'_>,
    mise: Option<&velnor_model::MiseBinary>,
) -> Result<RenderedJob, Vec<RuleViolation>> {
    let steps = vec![
        install_helper(workflow.helper),
        RenderedStep {
            env: variables(&[
                ("GITHUB_TOKEN", "${{ github.token }}"),
                ("REPOSITORY", "${{ github.repository }}"),
                ("COMMIT", "${{ github.event.workflow_run.head_sha }}"),
            ]),
            ..RenderedStep::command(
                format!("Restart the {GATE_JOB} job that asked before CI ended"),
                "velnor-ci image wake --repo=\"$REPOSITORY\" --sha=\"$COMMIT\"".to_owned(),
                Trust::Generated,
            )
        },
    ];
    let job = RenderedJob {
        id: WAKE_JOB.to_owned(),
        condition: Some(expression(&same_repository_push_that_passed(workflow))),
        permissions: permissions(&[("actions", "write")]),
        runs_on: workflow.control_runner(),
        timeout_minutes: WAKE_TIMEOUT_MINUTES,
        steps: secure_with(workflow.helper, steps),
        ..RenderedJob::default()
    };
    let mut jobs = vec![job];
    if let Some(pools) = workflow.self_hosted {
        crate::self_hosted::move_default_hosted_jobs(&mut jobs, workflow.runners.hosted(), pools)?;
    }
    if let Some(binary) = mise {
        for job in &mut jobs {
            crate::mise_digest::select_for_job(job, binary);
        }
    }
    let boundary = check_oci_image_boundary(&jobs);
    if !boundary.is_empty() {
        return Err(boundary);
    }
    let rendered = RenderedWorkflow { jobs };
    check_rules(&rendered)?;
    Ok(rendered.jobs.into_iter().next().unwrap_or_default())
}

pub fn trusted_wake_steps(
    workflow: &ImageWorkflow<'_>,
    mise: Option<&velnor_model::MiseBinary>,
) -> Result<Option<String>, Vec<RuleViolation>> {
    workflow
        .woken()
        .then(|| {
            wake_job(workflow, mise)
                .map(|job| crate::token_trust::trusted_steps(&RenderedWorkflow { jobs: vec![job] }))
        })
        .transpose()
}

pub(crate) fn wake_workflow(
    workflow: &ImageWorkflow<'_>,
    job: &RenderedJob,
) -> Result<String, Vec<RuleViolation>> {
    let names = |items: &[&str]| Yaml::Seq(items.iter().map(|item| text(item)).collect());
    let triggers = Yaml::Map(vec![entry(
        "workflow_run",
        Yaml::Map(vec![
            entry("workflows", names(&[WORKFLOW_NAME])),
            entry("types", names(&["completed"])),
            entry("branches", names(&[workflow.branch])),
        ]),
    )]);
    let concurrency = RenderedConcurrency {
        group: format!("{WAKE_JOB}-${{{{ github.event.workflow_run.head_sha }}}}"),
        cancel_in_progress: false,
        queue: None,
    };
    let document = [
        Some(entry("name", text("Image wake"))),
        Some(entry("on", triggers)),
        Some(entry("permissions", Yaml::Map(Vec::new()))),
        defaults(std::slice::from_ref(job)).map(|value| entry("defaults", value)),
        Some(entry(
            "jobs",
            Yaml::Map(vec![(
                job.id.clone(),
                yaml_job(
                    &RenderedJob {
                        concurrency: Some(concurrency),
                        ..job.clone()
                    },
                    ShellcheckMarks::Jobs,
                ),
            )]),
        )),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let file = seal(GENERATED_HEADER, &emit(&document));
    if file.len() > MAX_WORKFLOW_BYTES {
        return Err(vec![crate::rule_messages::size_report::too_large(
            IMAGE_WAKE_WORKFLOW_PATH.as_str(),
            &file,
        )]);
    }
    Ok(file)
}
