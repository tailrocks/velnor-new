// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{AssetPlan, BuildTools, ReleasePlan};

use crate::release_binaries::{download, upload};
use crate::release_family::{COMMIT_OUTPUT, TAG_OUTPUT, after_the_family};
use crate::release_source::{PUSHED_COMMIT, Source};
use crate::release_steps::{checkout, permissions, variables};
use crate::release_tools::{exec, isolation_env, tool_steps_for_files};
use crate::rules::{RenderedJob, RenderedStep, Trust, Value};

pub(crate) fn asset_build_id(name: &str) -> String {
    format!("build-asset-{name}")
}

pub(crate) fn asset_artifact_name(name: &str) -> String {
    format!("asset-{name}")
}

pub(crate) fn asset_downloads(plan: &ReleasePlan) -> Vec<RenderedStep> {
    plan.assets
        .iter()
        .map(|asset| download(asset_artifact_name(&asset.name)))
        .collect()
}

fn asset_build_steps(
    asset: &AssetPlan,
    source: &str,
    same_commit: RenderedStep,
    extra_env: &[(&str, &str)],
    tools: Option<&BuildTools>,
) -> Vec<RenderedStep> {
    let mut steps = vec![
        RenderedStep {
            id: Some("source".to_owned()),
            ..checkout(source, 0)
        },
        same_commit,
    ];
    let specs: &[String] = if asset.tools.is_empty() {
        &[]
    } else {
        tools.map_or(&[], |tools| tools.asset_tools(&asset.name))
    };
    let refs: Vec<&str> = specs.iter().map(String::as_str).collect();
    if let Some(files) = tools.and_then(|tools| tools.asset_tool_files(&asset.name)) {
        steps.extend(tool_steps_for_files(files));
    }
    for (index, cmd) in asset.run.iter().enumerate() {
        let step_name = if asset.run.len() == 1 {
            format!("Build {}", asset.name)
        } else {
            format!("Build {} ({})", asset.name, index + 1)
        };
        let run_str = if specs.is_empty() {
            cmd.clone()
        } else {
            exec(&refs, cmd)
        };
        let mut step_env = variables(extra_env);
        for (key, value) in &asset.env {
            step_env.push((key.clone(), Value::Text(value.clone())));
        }
        steps.push(RenderedStep {
            env: step_env,
            ..RenderedStep::command(step_name, run_str, Trust::Configured)
        });
    }
    steps.push(upload(asset_artifact_name(&asset.name), asset.file.clone()));
    steps
}

pub(crate) fn preview_asset_build_job(
    asset: &AssetPlan,
    tools: Option<&BuildTools>,
    attempt_guard: RenderedStep,
    condition: String,
) -> RenderedJob {
    let same_commit = RenderedStep {
        env: variables(&[
            ("PUSHED", PUSHED_COMMIT),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..RenderedStep::command(
            "Check that the checkout is the pushed commit".to_owned(),
            "test -n \"$PUSHED\" -a \"$CHECKED_OUT\" = \"$PUSHED\"".to_owned(),
            Trust::Generated,
        )
    };
    let mut steps = vec![attempt_guard];
    steps.extend(asset_build_steps(
        asset,
        PUSHED_COMMIT,
        same_commit,
        &[("VELNOR_COMMIT", PUSHED_COMMIT)],
        tools,
    ));
    RenderedJob {
        id: asset_build_id(&asset.name),
        needs: vec!["preview-version".to_owned()],
        condition: Some(condition),
        permissions: permissions(&[("contents", "read")]),
        runs_on: asset.runs_on.clone(),
        timeout_minutes: asset.timeout_minutes,
        env: isolation_env(),
        steps,
        ..RenderedJob::default()
    }
}

pub(crate) fn family_asset_build_job(
    asset: &AssetPlan,
    source: &Source,
    tools: Option<&BuildTools>,
) -> RenderedJob {
    let reference = format!("refs/tags/${{{{ {TAG_OUTPUT} }}}}");
    let tag = format!("${{{{ {TAG_OUTPUT} }}}}");
    let same_commit = RenderedStep {
        env: variables(&[
            ("VERIFIED", source.verified),
            ("FAMILY", &format!("${{{{ {COMMIT_OUTPUT} }}}}")),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..RenderedStep::command(
            "Check that the family tag is on the verified commit itself".to_owned(),
            "test -n \"$VERIFIED\" -a \"$CHECKED_OUT\" = \"$VERIFIED\" -a \"$FAMILY\" = \"$VERIFIED\""
                .to_owned(),
            Trust::Generated,
        )
    };
    RenderedJob {
        permissions: permissions(&[("contents", "read")]),
        runs_on: asset.runs_on.clone(),
        timeout_minutes: asset.timeout_minutes,
        env: isolation_env(),
        steps: asset_build_steps(
            asset,
            &reference,
            same_commit,
            &[("VELNOR_COMMIT", source.verified), ("VELNOR_TAG", &tag)],
            tools,
        ),
        ..after_the_family(&asset_build_id(&asset.name), Vec::new(), source)
    }
}
