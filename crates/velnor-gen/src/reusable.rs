// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    HelperRelease, PrivateSources, RUNNER_X64, RepoPath, RepoView, Routing, RunnerLabel,
    RustCiConfig, WORKFLOWS_CONFIG_PATH, WorkflowPlan,
};
use velnor_render::render_reusable;
use velnor_workflows::{WorkflowsError, WorkflowsPlan};

use crate::job_authority;
use crate::{GenerateError, PrivateSourcesRefusal};

fn read_plan(
    view: &RepoView,
    helper: &HelperRelease,
    config: &RustCiConfig,
) -> Result<Option<WorkflowsPlan>, GenerateError> {
    let Some(bytes) = view.files.get(&WORKFLOWS_CONFIG_PATH) else {
        return Ok(None);
    };
    let text = std::str::from_utf8(bytes)
        .map_err(|_| GenerateError::ReleaseFileNotUtf8(WORKFLOWS_CONFIG_PATH))?;
    WorkflowsPlan::read_for(
        text,
        crate::release::release_runners(helper),
        config.fork_fallback(),
        helper.version(),
    )
    .map(Some)
    .map_err(GenerateError::Workflows)
}

pub(crate) fn self_hosted_labels(
    view: &RepoView,
    helper: &HelperRelease,
    config: &RustCiConfig,
) -> Result<Vec<String>, GenerateError> {
    Ok(read_plan(view, helper, config)?
        .iter()
        .flat_map(WorkflowsPlan::self_hosted_labels)
        .map(str::to_owned)
        .collect())
}

pub(crate) fn reusable_workflows(
    view: &RepoView,
    helper: &HelperRelease,
    rust_ci: &WorkflowPlan,
    config: &RustCiConfig,
    cleanup_runner: Option<&RunnerLabel>,
    listed: &[RepoPath],
) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    let Some(mut plan) = read_plan(view, helper, config)? else {
        return Ok(BTreeMap::new());
    };
    if config
        .private_sources
        .as_ref()
        .is_some_and(PrivateSources::requires_hosted_default_runner)
        && plan
            .self_hosted_labels()
            .iter()
            .any(|label| label.eq_ignore_ascii_case(RUNNER_X64))
    {
        return Err(GenerateError::PrivateSources(
            PrivateSourcesRefusal::ProducerNotHosted {
                label: RUNNER_X64.to_owned(),
                source: "workflows.toml",
            },
        ));
    }
    let runners: Vec<&str> = rust_ci
        .jobs
        .iter()
        .map(|job| job.runs_on.as_str())
        .chain(cleanup_runner.map(RunnerLabel::as_str))
        .collect();
    let trusted: Vec<&str> = rust_ci
        .trusted_runners
        .labels()
        .map(RunnerLabel::as_str)
        .collect();
    plan.reserve_against(&runners, &trusted)
        .map_err(GenerateError::Workflows)?;
    if config.gate_declared() {
        plan.reserve_gate(config.gate_runner.as_str())
            .map_err(GenerateError::Workflows)?;
    }
    let syntax = config.lint_syntax();
    let mut files = render_reusable(&plan, helper, syntax).map_err(GenerateError::Rules)?;
    let mut routed = false;
    for (workflow, (path, text)) in plan.workflows.iter_mut().zip(&files) {
        workflow.routing = job_authority::routing(listed, &repo_path(path)?, text);
        routed |= workflow.routing != Routing::Unchanged;
    }
    if routed {
        files = render_reusable(&plan, helper, syntax).map_err(GenerateError::Rules)?;
    }
    let files = files
        .into_iter()
        .map(|(path, text)| Ok((repo_path(&path)?, text)))
        .collect::<Result<BTreeMap<_, _>, GenerateError>>()?;
    Ok(files)
}

fn repo_path(path: &str) -> Result<RepoPath, GenerateError> {
    RepoPath::new(path)
        .map_err(|error| GenerateError::Workflows(WorkflowsError::invalid(error.to_string())))
}
