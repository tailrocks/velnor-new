// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{AssetPlan, BuildTools, ReleasePlan};

use crate::release_binaries::{command, download, upload};
use crate::release_family::{COMMIT_OUTPUT, TAG_OUTPUT, after_the_family};
use crate::release_source::{PUSHED_COMMIT, Source};
use crate::release_steps::{checkout, permissions, shell_word, variables};
use crate::release_tools::{ISOLATION, exec, install_mise_binary, isolation_env};
use crate::rules::{RenderedJob, RenderedStep, Value};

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

fn asset_job_env(asset: &AssetPlan) -> Vec<(String, Value)> {
    let mut env = isolation_env();
    for (key, value) in &asset.env {
        env.push((key.clone(), Value::Text(value.clone())));
    }
    env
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
    if !asset.tools.is_empty() {
        steps.push(install_mise_binary());
        let install_args = specs
            .iter()
            .map(|spec| shell_word(spec))
            .collect::<Vec<_>>()
            .join(" ");
        steps.push(command(
            format!("Install {}", specs.join(", ")),
            format!("mise {ISOLATION} install {install_args}"),
        ));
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
        steps.push(RenderedStep {
            env: variables(extra_env),
            ..command(step_name, run_str)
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
        ..command(
            "Check that the checkout is the pushed commit".to_owned(),
            "test -n \"$PUSHED\" -a \"$CHECKED_OUT\" = \"$PUSHED\"".to_owned(),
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
        env: asset_job_env(asset),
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
        ..command(
            "Check that the family tag is on the verified commit itself".to_owned(),
            "test -n \"$VERIFIED\" -a \"$CHECKED_OUT\" = \"$VERIFIED\" -a \"$FAMILY\" = \"$VERIFIED\""
                .to_owned(),
        )
    };
    RenderedJob {
        permissions: permissions(&[("contents", "read")]),
        runs_on: asset.runs_on.clone(),
        timeout_minutes: asset.timeout_minutes,
        env: asset_job_env(asset),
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
