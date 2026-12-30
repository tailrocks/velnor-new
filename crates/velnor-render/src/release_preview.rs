// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    HelperRelease, LintSyntax, MiseBinary, PREVIEW_WORKFLOW_PATH, PrivateSources, RepoPath,
    SelfHostedPools,
};
use velnor_release::{BuildTools, PreviewPlan, ReleasePlan};

use crate::release::{RELEASE_HEADER, escape_filter, tools_resolved};
use crate::release_assets::COMMIT_FILE;
use crate::release_binaries::build_id;
use crate::release_checks::dist_collisions;
use crate::release_custom_assets::{asset_build_id, preview_asset_build_job};
use crate::release_source::PUSHED_COMMIT;
use crate::release_steps::{require_app_token_helper, revoke_app_token};
use crate::rules::{MAX_WORKFLOW_BYTES, RenderedWorkflow, RuleViolation, check_rules};
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};

mod jobs;
mod post_publish;
use jobs::{
    VERSION_FILE, after_version, archive_names, attempt_guard, build_job, publish_job, sums_job,
    version_job,
};

const CONCURRENCY_GROUP: &str = "${{ github.event_name == 'push' && github.run_attempt == '1' && 'preview' || format('preview-run-{0}', github.run_id) }}";

#[derive(Clone, Copy)]
pub(crate) struct PreviewRender<'a> {
    pub(crate) pinned: (Option<&'a MiseBinary>, Option<SelfHostedPools<'a>>),
    pub(crate) tools: Option<&'a BuildTools>,
    pub(crate) syntax: LintSyntax,
}

pub(crate) fn append_preview(
    files: &mut BTreeMap<RepoPath, String>,
    plan: &ReleasePlan,
    helper: &HelperRelease,
    branch: &str,
    private: Option<&PrivateSources>,
    render: PreviewRender<'_>,
) -> Result<(), Vec<RuleViolation>> {
    if let Some(preview) = &plan.preview {
        files.insert(
            PREVIEW_WORKFLOW_PATH,
            render_preview(plan, preview, helper, branch, private, render)?,
        );
    }
    Ok(())
}

pub(crate) fn render_preview(
    plan: &ReleasePlan,
    preview: &PreviewPlan,
    helper: &HelperRelease,
    branch: &str,
    private: Option<&PrivateSources>,
    render: PreviewRender<'_>,
) -> Result<String, Vec<RuleViolation>> {
    let PreviewRender {
        pinned: (mise, self_hosted),
        tools,
        syntax,
    } = render;
    let collisions = dist_collisions(plan);
    if !collisions.is_empty() {
        return Err(collisions);
    }
    tools_resolved(plan, tools)?;
    let archives = archive_names(plan);
    let archives_csv = archives.join(",");
    let mut files = archives;
    files.push(COMMIT_FILE.to_owned());
    files.push(VERSION_FILE.to_owned());
    let files_csv = files.join(",");
    let mut rendered_jobs = vec![version_job(plan, helper, tools, &archives_csv)];
    let mut build_ids = Vec::new();
    if let Some(tools) = tools {
        for binary in &plan.binaries {
            for platform in &binary.platforms {
                build_ids.push(build_id(&binary.package, *platform));
                rendered_jobs.push(build_job(binary, *platform, plan, helper, private, tools));
            }
        }
    }
    for asset in &plan.assets {
        build_ids.push(asset_build_id(&asset.name));
        rendered_jobs.push(preview_asset_build_job(
            asset,
            tools,
            attempt_guard(),
            after_version(),
        ));
    }
    rendered_jobs.push(sums_job(plan, build_ids));
    rendered_jobs.push(publish_job(plan, helper, &archives_csv, &files_csv));
    rendered_jobs.push(post_publish::prune_job(
        plan,
        preview,
        helper,
        &archives_csv,
    ));
    if let Some(tap) = &plan.tap {
        rendered_jobs.push(post_publish::notify_tap_job(
            plan,
            tap,
            preview,
            helper,
            &archives_csv,
        ));
    }
    if let Some(sources) = private {
        crate::private_handoff::derived::release(
            &mut rendered_jobs,
            sources,
            (PUSHED_COMMIT, helper),
            crate::private_handoff::hold::Reruns::AllJobsOnly,
        );
        if let Some(producer) = rendered_jobs
            .iter_mut()
            .find(|job| job.id == velnor_model::PRIVATE_SOURCES_JOB.to_string())
        {
            producer.steps.insert(0, attempt_guard());
        }
    }
    if let Some(pools) = self_hosted {
        crate::self_hosted::move_default_hosted_jobs(
            &mut rendered_jobs,
            plan.runners.hosted(),
            pools,
        )?;
    }
    let rendered = RenderedWorkflow {
        jobs: rendered_jobs
            .into_iter()
            .map(revoke_app_token)
            .map(|job| crate::mise_digest::pin_to_runner_platform(job, Some(helper), mise))
            .collect(),
    };
    check_rules(&rendered)?;
    require_app_token_helper(&rendered.jobs, helper)?;
    let isolation = crate::release_isolation::violations(&rendered);
    if !isolation.is_empty() {
        return Err(isolation);
    }
    emit_preview(branch, plan.tap.is_some(), &rendered, syntax)
}

fn emit_preview(
    branch: &str,
    has_tap: bool,
    rendered: &RenderedWorkflow,
    syntax: LintSyntax,
) -> Result<String, Vec<RuleViolation>> {
    let workflow = [
        entry("name", text("Preview")),
        entry("on", preview_trigger(branch)),
        entry("permissions", Yaml::Map(Vec::new())),
        entry("concurrency", preview_concurrency(has_tap, syntax)),
        entry(
            "jobs",
            Yaml::Map(
                rendered
                    .jobs
                    .iter()
                    .map(|job| (job.id.clone(), yaml_job(job, ShellcheckMarks::Jobs, syntax)))
                    .collect(),
            ),
        ),
    ];
    let file = crate::seal(RELEASE_HEADER, &emit(&workflow, syntax));
    if file.len() > MAX_WORKFLOW_BYTES {
        return Err(vec![crate::rule_messages::size_report::too_large(
            PREVIEW_WORKFLOW_PATH.as_str(),
            &file,
        )]);
    }
    Ok(file)
}

fn preview_concurrency(has_tap: bool, syntax: LintSyntax) -> Yaml {
    let cancel = Yaml::Bool(true);
    let cancel = if has_tap {
        Yaml::Noted(
            syntax.ignore("concurrency-cancels-release"),
            Box::new(cancel),
        )
    } else {
        cancel
    };
    Yaml::Map(vec![
        entry("group", Yaml::Expr(CONCURRENCY_GROUP.to_owned())),
        entry("cancel-in-progress", cancel),
    ])
}

fn preview_trigger(branch: &str) -> Yaml {
    Yaml::Map(vec![
        entry(
            "push",
            Yaml::Map(vec![entry(
                "branches",
                Yaml::Seq(vec![text(&escape_filter(branch))]),
            )]),
        ),
        entry("workflow_dispatch", Yaml::Map(Vec::new())),
    ])
}
