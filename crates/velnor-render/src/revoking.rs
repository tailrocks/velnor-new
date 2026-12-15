// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::HelperRelease;

use crate::release_steps::{RELEASE_APP_HELPER_MINT, expression, variables};
use crate::rules::RenderedStep;

const TOKEN_VARIABLE: &str = "VELNOR_PRIVATE_TOKEN";
const REVOKE_TOKEN_HELPER: (u64, u64, u64) = RELEASE_APP_HELPER_MINT;
const BACKSTOP: &str = "Revoke the private sources token";

pub(crate) fn held(token: &str) -> String {
    format!("steps.{token}.outputs.token != ''")
}

pub(crate) fn condition(token: &str) -> String {
    expression(&format!("always() && {}", held(token)))
}

pub(crate) fn revoke(name: &str, token: &str) -> RenderedStep {
    let output = format!("${{{{ steps.{token}.outputs.token }}}}");
    RenderedStep {
        name: name.to_owned(),
        condition: Some(condition(token)),
        continue_on_error: true,
        env: variables(&[
            ("VELNOR_APP_TOKEN", output.as_str()),
            ("VELNOR_API_URL", "${{ github.api_url }}"),
        ]),
        run: Some("velnor-ci revoke-token".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn backstop(token: &str) -> RenderedStep {
    revoke(BACKSTOP, token)
}

pub(crate) fn supported_by(release: &HelperRelease, steps: Vec<RenderedStep>) -> Vec<RenderedStep> {
    if release.version().at_least(REVOKE_TOKEN_HELPER) {
        return steps;
    }
    steps
        .into_iter()
        .filter(|step| step.name != BACKSTOP)
        .collect()
}

fn bare(condition: &str) -> &str {
    condition
        .strip_prefix("${{ ")
        .and_then(|rest| rest.strip_suffix(" }}"))
        .unwrap_or(condition)
}

pub(crate) fn consume(
    step: RenderedStep,
    token: &str,
    without_token: Option<&str>,
) -> Vec<RenderedStep> {
    let (step, twin) = credentialed(step, token, without_token);
    consumed(step, twin, token)
}

pub(crate) fn consume_with_fallback_condition(
    step: RenderedStep,
    token: &str,
    without_token: &str,
    fallback_condition: &str,
) -> Vec<RenderedStep> {
    let (step, twin) = credentialed(step, token, Some(without_token));
    let twin = twin.map(|mut twin| {
        twin.condition = Some(expression(&format!(
            "({fallback_condition}) && steps.{token}.outputs.token == ''"
        )));
        twin
    });
    consumed(step, twin, token)
}

fn consumed(step: RenderedStep, twin: Option<RenderedStep>, token: &str) -> Vec<RenderedStep> {
    std::iter::once(step)
        .chain([backstop(token)])
        .chain(twin)
        .collect()
}

pub(crate) fn consume_all(
    steps: Vec<RenderedStep>,
    token: &str,
    without_token: Option<&str>,
) -> Vec<RenderedStep> {
    let (mut consumed, twins): (Vec<_>, Vec<_>) = steps
        .into_iter()
        .map(|step| credentialed(step, token, without_token))
        .unzip();
    consumed.push(backstop(token));
    consumed.extend(twins.into_iter().flatten());
    consumed
}

fn credentialed(
    step: RenderedStep,
    token: &str,
    without_token: Option<&str>,
) -> (RenderedStep, Option<RenderedStep>) {
    let condition = match step.condition.as_deref() {
        Some(own) => format!("always() && ({}) && {}", bare(own), held(token)),
        None => format!("always() && {}", held(token)),
    };
    let twin = without_token.map(|name| {
        let absent = format!("steps.{token}.outputs.token == ''");
        RenderedStep {
            name: name.to_owned(),
            condition: Some(expression(&match step.condition.as_deref() {
                Some(own) => format!("({}) && {absent}", bare(own)),
                None => absent,
            })),
            env: step
                .env
                .iter()
                .filter(|(key, _)| key != TOKEN_VARIABLE)
                .cloned()
                .collect(),
            id: None,
            ..step.clone()
        }
    });
    (
        RenderedStep {
            condition: Some(expression(&condition)),
            ..step
        },
        twin,
    )
}

pub(crate) fn is_revoke(step: &RenderedStep) -> bool {
    step.condition.as_deref().is_some_and(|text| {
        text.strip_prefix("${{ always() && steps.")
            .and_then(|rest| rest.strip_suffix(".outputs.token != '' }}"))
            .is_some_and(|token| !token.is_empty() && !token.contains(['.', ' ', '\'']))
    })
}
