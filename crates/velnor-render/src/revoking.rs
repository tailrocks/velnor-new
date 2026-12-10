// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_steps::{expression, variables};
use crate::rules::RenderedStep;

const TOKEN_VARIABLE: &str = "VELNOR_PRIVATE_TOKEN";

pub(crate) fn held(token: &str) -> String {
    format!("steps.{token}.outputs.token != ''")
}

pub(crate) fn condition(token: &str) -> String {
    expression(&format!("always() && {}", held(token)))
}

pub(crate) fn revoke(name: &str, token: &str) -> RenderedStep {
    RenderedStep {
        name: name.to_owned(),
        condition: Some(condition(token)),
        continue_on_error: true,
        env: variables(&[
            (
                "VELNOR_APP_TOKEN",
                &format!("${{{{ steps.{token}.outputs.token }}}}"),
            ),
            ("VELNOR_API_URL", "${{ github.api_url }}"),
        ]),
        run: Some("velnor-ci revoke-token".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn backstop(token: &str) -> RenderedStep {
    revoke("Revoke the private sources token", token)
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
    [
        RenderedStep {
            condition: Some(condition(token)),
            ..step
        },
        backstop(token),
    ]
    .into_iter()
    .chain(twin)
    .collect()
}

pub(crate) fn is_revoke(step: &RenderedStep) -> bool {
    step.condition.as_deref().is_some_and(|text| {
        text.strip_prefix("${{ always() && steps.")
            .and_then(|rest| rest.strip_suffix(".outputs.token != '' }}"))
            .is_some_and(|token| !token.is_empty() && !token.contains(['.', ' ', '\'']))
    })
}
