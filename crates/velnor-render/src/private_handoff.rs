// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::ReleaseAsset;

use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};
use crate::yaml::{Yaml, entry, text};

pub(crate) mod ci;
pub(crate) mod derived;
pub(crate) mod hold;
pub(crate) mod producer;
pub(crate) mod recipients;

pub(crate) const KEY_STEP: &str = "velnor_key";
pub(crate) const RECIPIENTS: &str = "VELNOR_SOURCES_RECIPIENTS";
pub(crate) const SIGNING_SECRET: &str = "secrets.sources_signing_key";
const HANDOFF_DIRECTORY: &str = "\"$RUNNER_TEMP/velnor-handoff\"";

pub(crate) fn trusted_run() -> String {
    "(github.event_name != 'pull_request' || (github.event.pull_request.head.repo.full_name == github.repository && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]')))".to_owned()
}

pub(crate) fn environment(name: &str, no_deployment: bool) -> Yaml {
    if no_deployment {
        Yaml::Map(vec![
            entry("name", text(name)),
            entry("deployment", Yaml::Bool(false)),
        ])
    } else {
        text(name)
    }
}

pub(crate) fn api_env() -> Vec<(String, Value)> {
    vec![
        (
            "GITHUB_TOKEN".to_owned(),
            Value::Expr("${{ github.token }}".to_owned()),
        ),
        (
            "VELNOR_API_URL".to_owned(),
            Value::Expr("${{ github.api_url }}".to_owned()),
        ),
    ]
}

pub(crate) fn keygen() -> RenderedStep {
    RenderedStep {
        id: Some(KEY_STEP.to_owned()),
        name: "Generate the key of this job".to_owned(),
        run: Some("velnor-ci sources keygen".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn key() -> RenderedStep {
    RenderedStep {
        name: "velnor-key".to_owned(),
        name_expression: Some(format!(
            "velnor-key ${{{{ steps.{KEY_STEP}.outputs.public }}}}"
        )),
        run: Some("true".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn asset_arguments(assets: &[ReleaseAsset]) -> String {
    assets
        .iter()
        .map(|asset| format!(" --asset {}", shell_word(&asset.argument())))
        .collect::<Vec<String>>()
        .concat()
}

pub(crate) fn open(
    job_key: &str,
    signing_public_key: &str,
    assets: &[ReleaseAsset],
) -> RenderedStep {
    let assets = asset_arguments(assets);
    RenderedStep {
        name: "Open the sealed private sources of this job".to_owned(),
        env: api_env(),
        run: Some(format!(
            "velnor-ci sources open --from {HANDOFF_DIRECTORY} --public-key {signing_public_key} --job-key {job_key}{assets}"
        )),
        ..RenderedStep::generated()
    }
}

pub(crate) fn consumer_steps(
    job_key: &str,
    signing_public_key: &str,
    fetch: RenderedStep,
    condition: Option<&str>,
) -> Vec<RenderedStep> {
    [keygen(), key(), open(job_key, signing_public_key, &[])]
        .into_iter()
        .map(|step| RenderedStep {
            condition: condition.map(str::to_owned),
            ..step
        })
        .chain([fetch])
        .collect()
}
