// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::LintSyntax;

use super::{
    BuildTools, FAMILY_TAG_PUSH_CONCURRENCY_HELPER, HelperRelease, MAX_WORKFLOW_BYTES,
    PrivateSources, RELEASE_HEADER, RELEASE_WORKFLOW_PATH, ReleasePlan, RepoPath, RuleViolation,
    ShellcheckMarks, Yaml, emit, entry, rendered_release, source_of, text, trigger, yaml_job,
};

pub fn trusted_release_steps(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
    mise: Option<&velnor_model::MiseBinary>,
    tools: Option<&BuildTools>,
    syntax: LintSyntax,
) -> Result<String, Vec<RuleViolation>> {
    rendered_release(plan, helper, private, (mise, None), tools)
        .map(|rendered| crate::token_trust::trusted_steps(&rendered, syntax))
}

pub fn render_release_with_mise(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    branch: &str,
    private: Option<&PrivateSources>,
    (mise, self_hosted): (
        Option<&velnor_model::MiseBinary>,
        Option<velnor_model::SelfHostedPools<'_>>,
    ),
    tools: Option<&BuildTools>,
    syntax: LintSyntax,
) -> Result<BTreeMap<RepoPath, String>, Vec<RuleViolation>> {
    let source = source_of(plan);
    let rendered = rendered_release(plan, helper, private, (mise, self_hosted), tools)?;
    let workflow = [
        Some(entry("name", text("Release"))),
        Some(entry("on", trigger(plan, branch, &source, syntax))),
        Some(entry("permissions", Yaml::Map(Vec::new()))),
        Some(entry(
            "concurrency",
            Yaml::Map(vec![
                entry(
                    "group",
                    Yaml::Expr(format!(
                        "release-{}",
                        if source.tag_push
                            && plan.family.is_some()
                            && helper
                                .version()
                                .at_least(FAMILY_TAG_PUSH_CONCURRENCY_HELPER)
                        {
                            "${{ github.ref }}"
                        } else if source.tag_push {
                            "${{ github.sha }}"
                        } else {
                            "${{ github.event.workflow_run.head_sha }}"
                        }
                    )),
                ),
                entry("cancel-in-progress", Yaml::Bool(false)),
            ]),
        )),
        crate::helper_integrity::defaults(&rendered.jobs).map(|value| entry("defaults", value)),
        Some(entry(
            "jobs",
            Yaml::Map(
                rendered
                    .jobs
                    .iter()
                    .map(|job| (job.id.clone(), yaml_job(job, ShellcheckMarks::Jobs, syntax)))
                    .collect(),
            ),
        )),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let file = crate::seal(RELEASE_HEADER, &emit(&workflow, syntax));
    if file.len() > MAX_WORKFLOW_BYTES {
        return Err(vec![crate::rule_messages::size_report::too_large(
            RELEASE_WORKFLOW_PATH.as_str(),
            &file,
        )]);
    }
    let mut files = BTreeMap::from([(RELEASE_WORKFLOW_PATH, file)]);
    crate::release_preview::append_preview(
        &mut files,
        plan,
        helper,
        branch,
        private,
        crate::release_preview::PreviewRender {
            pinned: (mise, self_hosted),
            tools,
            syntax,
        },
    )?;
    Ok(files)
}
