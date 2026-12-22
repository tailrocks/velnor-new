// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::{IMAGE_OCI_HELPER, IMAGE_WAKE_HELPER};

use std::collections::BTreeMap;

use velnor_model::{
    CancelSupersededPush, CratesMirror, HelperRelease, ImageConfig, ImagePrBuild, PrivateSources,
    RepoPath, RunnerLabel, Step,
};

use velnor_release::ReleaseRunners;

use crate::helper_integrity::{defaults, secure_with};
use crate::image_advance::advance_job;
use crate::image_boundary::{check_image_boundary, check_oci_image_boundary};
use crate::image_build::build_job;
use crate::image_changes::changes_job;
use crate::image_check::check_job;
use crate::image_gate::{EXEMPTIONS_JOB, admin_token, exemptions_job, gate_job};
use crate::image_group::compile_groups;
mod pinned;
mod trusted;

use crate::image_oci::{oci_job, oci_publish_job};
pub(crate) use crate::image_paths::image_paths;
use crate::image_publish::publish_job;
use crate::image_release::{authority_job, promote_job};
use crate::image_wake::{insert_gate, wake_job, wake_workflow};
use crate::release_steps::{require_app_token_helper, revoke_app_token};
use crate::rules::{RenderedJob, RuleViolation, check_rules};
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};
use crate::{GENERATED_HEADER, MAX_WORKFLOW_BYTES, RenderedWorkflow, seal};
use pinned::pinned_jobs;
pub use trusted::trusted_image_steps;

pub const IMAGE_WORKFLOW_PATH: RepoPath = RepoPath::from_static(".github/workflows/image.yml");
pub const IMAGE_WAKE_WORKFLOW_PATH: RepoPath =
    RepoPath::from_static(".github/workflows/image-wake.yml");
pub const IMAGE_ENVIRONMENT: &str = "images";
pub const IMAGE_BUILDKIT: &str =
    "moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
pub const IMAGE_SYSROOT_LOCK: &str = ".velnor/image-sysroot.lock";
pub const IMAGE_TARGET: &str = "x86_64-unknown-linux-gnu";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageMbx {
    Off,
    Private,
    Shared,
}

#[derive(Debug, Clone)]
pub struct ImageBuild<'a> {
    pub image: &'a ImageConfig,
    pub root: &'a str,
    pub packages: Vec<&'a str>,
    pub publish_runner: Option<&'a RunnerLabel>,
}

#[derive(Debug, Clone)]
pub struct ImageWorkflow<'a> {
    pub images: Vec<ImageBuild<'a>>,
    pub helper: &'a HelperRelease,
    pub repository: &'a str,
    pub branch: &'a str,
    pub required_check: &'a str,
    pub runner: &'a RunnerLabel,
    pub control_runner: Option<&'a RunnerLabel>,
    pub self_hosted: Option<velnor_model::SelfHostedPools<'a>>,
    pub private: Option<&'a PrivateSources>,
    pub mirror: Option<&'a CratesMirror>,
    pub sources: Vec<Step>,
    pub mbx: ImageMbx,
    pub skip_draft_pull_requests: bool,
    pub cancel_superseded_push: CancelSupersededPush,
    pub runners: ReleaseRunners,
}

impl ImageWorkflow<'_> {
    pub(crate) fn control_runner(&self) -> String {
        self.control_runner
            .map_or_else(|| self.runners.hosted().to_owned(), ToString::to_string)
    }

    pub(crate) fn publish_runner(&self, build: &ImageBuild<'_>) -> String {
        build.publish_runner.unwrap_or(self.runner).to_string()
    }

    pub(crate) fn woken(&self) -> bool {
        self.helper.version().at_least(IMAGE_WAKE_HELPER)
    }

    pub(crate) fn pr_only_checks(&self) -> Vec<String> {
        let mut checks: Vec<String> = self
            .images
            .iter()
            .flat_map(|build| build.image.pr_only_checks.iter().cloned())
            .collect();
        checks.sort();
        checks.dedup();
        checks
    }
}

pub(crate) const IMAGE_CHECK_LABEL: &str = "image-check";

pub(crate) fn unrelated_event() -> String {
    format!(
        "(github.event.action == 'edited' && github.event.changes.base == null) || (github.event.action == 'labeled' && github.event.label.name != '{IMAGE_CHECK_LABEL}')"
    )
}

pub(crate) struct Events<'a> {
    pub(crate) repository: &'a str,
    pub(crate) branch: &'a str,
    pub(crate) skip_drafts: bool,
    pub(crate) bots: bool,
}

impl Events<'_> {
    pub(crate) fn branch_push(&self) -> String {
        format!(
            "github.event_name == 'push' && github.ref == 'refs/heads/{}' && github.repository == '{}'",
            self.branch, self.repository
        )
    }

    pub(crate) fn tag_push(&self, image: &ImageConfig) -> String {
        format!(
            "github.event_name == 'push' && startsWith(github.ref, 'refs/tags/{}-v') && github.repository == '{}'",
            image.name, self.repository
        )
    }

    pub(crate) fn pull_request(&self) -> String {
        let draft = if self.skip_drafts {
            " && github.event.pull_request.draft != true"
        } else {
            ""
        };
        let bots = if self.bots {
            ""
        } else {
            " && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]')"
        };
        let unrelated = unrelated_event();
        format!(
            "github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository{bots} && contains(github.event.pull_request.labels.*.name, '{IMAGE_CHECK_LABEL}') && !({unrelated}){draft}"
        )
    }

    pub(crate) fn merge_group(&self) -> String {
        format!(
            "github.event_name == 'merge_group' && github.repository == '{}'",
            self.repository
        )
    }

    pub(crate) fn checked(&self) -> String {
        format!("({}) || ({})", self.pull_request(), self.merge_group())
    }
}

fn admin_position(job: &RenderedJob) -> Option<usize> {
    if job.id == EXEMPTIONS_JOB {
        Some(1)
    } else if job.id.ends_with("-authority") {
        Some(3)
    } else {
        None
    }
}

fn image_jobs(workflow: &ImageWorkflow<'_>) -> Vec<RenderedJob> {
    let events = Events {
        repository: workflow.repository,
        branch: workflow.branch,
        skip_drafts: workflow.skip_draft_pull_requests,
        bots: workflow.private.is_none(),
    };
    let mut jobs: Vec<RenderedJob> = Vec::new();
    if !workflow.pr_only_checks().is_empty() {
        jobs.push(exemptions_job(workflow, &events));
    }
    if !workflow.woken() {
        jobs.push(gate_job(workflow, &events));
    }
    jobs.extend(changes_job(workflow, &events));
    let split_oci = workflow.helper.version().at_least(IMAGE_OCI_HELPER);
    for group in compile_groups(&workflow.images) {
        jobs.push(build_job(workflow, &group, &events));
        for build in &group.members {
            jobs.extend(check_job(workflow, build, &group.id(), &events));
            if split_oci {
                jobs.push(oci_job(workflow, build, &group.id(), &events));
                jobs.push(oci_publish_job(workflow, build, &events));
            } else {
                jobs.push(publish_job(workflow, build, &group.id(), &events));
            }
            jobs.extend(pinned_jobs(
                workflow,
                build,
                &group.id(),
                &events,
                split_oci,
            ));
            jobs.push(advance_job(workflow, build));
            jobs.push(authority_job(workflow, build, &events));
            jobs.push(promote_job(workflow, build));
        }
    }
    if workflow.woken() {
        insert_gate(&mut jobs, gate_job(workflow, &events), workflow);
    }
    if let Some(sources) = workflow.private {
        let (head, restore) = crate::image_build::producer_head(workflow);
        crate::private_handoff::derived::insert(
            &mut jobs,
            crate::private_handoff::derived::Derived {
                sources,
                head,
                restore,
                checked: true,
            },
        );
    }
    jobs.into_iter()
        .map(|job| {
            let job = match admin_position(&job) {
                Some(position) if !workflow.pr_only_checks().is_empty() => {
                    revoke_app_token(admin_token(workflow, job, position))
                }
                _ => job,
            };
            RenderedJob {
                steps: secure_with(workflow.helper, job.steps),
                ..job
            }
        })
        .collect()
}

pub fn render_image(
    workflow: &ImageWorkflow<'_>,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    render_image_with_mise(workflow, None)
}

pub(crate) fn rendered_image(
    workflow: &ImageWorkflow<'_>,
    mise: Option<&velnor_model::MiseBinary>,
) -> Result<RenderedWorkflow, Vec<RuleViolation>> {
    let mut jobs = image_jobs(workflow);
    if let Some(pools) = workflow.self_hosted {
        crate::self_hosted::move_default_hosted_jobs(&mut jobs, workflow.runners.hosted(), pools)?;
    }
    if let Some(binary) = mise {
        for job in &mut jobs {
            crate::mise_digest::select_for_job(job, binary);
        }
    }
    let boundary = if workflow.helper.version().at_least(IMAGE_OCI_HELPER) {
        check_oci_image_boundary(&jobs)
    } else {
        check_image_boundary(&jobs)
    };
    if !boundary.is_empty() {
        return Err(boundary);
    }
    let rendered = RenderedWorkflow { jobs };
    check_rules(&rendered)?;
    require_app_token_helper(&rendered.jobs, workflow.helper)?;
    Ok(rendered)
}

pub fn render_image_with_mise(
    workflow: &ImageWorkflow<'_>,
    mise: Option<&velnor_model::MiseBinary>,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    let rendered = rendered_image(workflow, mise)?;
    let document = [
        Some(entry("name", text("Image"))),
        Some(entry("on", triggers(workflow))),
        Some(entry("permissions", Yaml::Map(Vec::new()))),
        Some(entry(
            "concurrency",
            Yaml::Map(vec![
                entry(
                    "group",
                    Yaml::Expr(
                        "image-${{ github.event_name == 'push' && (github.run_attempt == 1 && %P% || format('rerun-{0}', github.run_id)) || github.ref }}${{ (%U%) && format('-unrelated-{0}', github.run_id) || '' }}"
                            .replace("%P%", push_group(workflow))
                            .replace("%U%", &unrelated_event()),
                    ),
                ),
                entry(
                    "cancel-in-progress",
                    Yaml::Expr(cancel_in_progress(workflow)),
                ),
            ]),
        )),
        Some(entry(
            "env",
            Yaml::Map(vec![
                entry("MISE_AUTO_INSTALL", text("false")),
                entry("RUSTUP_AUTO_INSTALL", text("0")),
            ]),
        )),
        defaults(&rendered.jobs).map(|value| entry("defaults", value)),
        Some(entry(
            "jobs",
            Yaml::Map(
                rendered
                    .jobs
                    .iter()
                    .map(|job| (job.id.clone(), yaml_job(job, ShellcheckMarks::Jobs)))
                    .collect(),
            ),
        )),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let file = seal(GENERATED_HEADER, &emit(&document));
    if file.len() > MAX_WORKFLOW_BYTES {
        return Err(vec![crate::rule_messages::size_report::too_large(
            IMAGE_WORKFLOW_PATH.as_str(),
            &file,
        )]);
    }
    let mut files = BTreeMap::from([(IMAGE_WORKFLOW_PATH, file)]);
    if workflow.woken() {
        let wake = wake_job(workflow, mise)?;
        files.insert(IMAGE_WAKE_WORKFLOW_PATH, wake_workflow(workflow, &wake)?);
    }
    Ok(files)
}

fn names(items: &[String]) -> Yaml {
    Yaml::Seq(items.iter().map(|item| text(item)).collect())
}

fn triggers(workflow: &ImageWorkflow<'_>) -> Yaml {
    let mut events = Vec::new();
    let reaching: Vec<&ImageBuild<'_>> = workflow
        .images
        .iter()
        .filter(|build| build.image.pr_build != ImagePrBuild::Off)
        .collect();
    if !reaching.is_empty() {
        let pull_request = vec![entry(
            "types",
            names(
                &[
                    "opened",
                    "synchronize",
                    "reopened",
                    "ready_for_review",
                    "edited",
                    "labeled",
                ]
                .map(str::to_owned),
            ),
        )];
        events.push(entry("pull_request", Yaml::Map(pull_request)));
        events.push(entry(
            "merge_group",
            Yaml::Map(vec![entry(
                "types",
                names(&["checks_requested".to_owned()]),
            )]),
        ));
    }
    events.push(entry(
        "push",
        Yaml::Map(vec![
            entry("branches", names(&[workflow.branch.to_owned()])),
            entry(
                "tags",
                names(
                    &workflow
                        .images
                        .iter()
                        .map(|build| build.image.tag_glob())
                        .collect::<Vec<_>>(),
                ),
            ),
        ]),
    ));
    Yaml::Map(events)
}

fn push_group(workflow: &ImageWorkflow<'_>) -> &'static str {
    if workflow.woken() {
        "format('push-{0}-{1}', github.ref, github.sha)"
    } else {
        "format('push-{0}', github.ref)"
    }
}

fn cancel_in_progress(workflow: &ImageWorkflow<'_>) -> String {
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
