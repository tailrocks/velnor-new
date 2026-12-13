// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Make, Reach, RetryContext};
use toml::Value;
use velnor_model::Weakening;

fn retry_effect(flaky_result: Option<&str>, subject: &str) -> String {
    match flaky_result {
        Some("pass") => format!("retries {subject}, so a flaky failure passes"),
        Some("fail") => format!("retries {subject}; a test that passes on retry still fails"),
        _ => format!("retries {subject} using Nextest's flaky-result policy"),
    }
}

fn retry_context(reach: &Reach<'_>, selected: &str, flaky_result: Option<&str>) -> String {
    let flaky_result =
        flaky_result.map_or_else(String::new, |result| format!(" flaky-result = {result}"));
    if selected == reach.name {
        flaky_result
    } else {
        format!(" inherited by profile.{selected}{flaky_result}")
    }
}

pub(super) fn retry_findings(
    reach: &Reach<'_>,
    retries: &Value,
    make: &Make<'_>,
) -> Vec<Weakening> {
    reach
        .contexts
        .iter()
        .filter(|context| context.retry_source.as_deref() == Some(reach.name))
        .map(|context| {
            let setting = retry_context(reach, &context.selected, context.flaky_result.as_deref());
            let mut finding = make(
                format!("profile.{} retries = {retries}{setting}", reach.name),
                retry_effect(
                    context.flaky_result.as_deref(),
                    &format!("every test in profile.{}", reach.name),
                ),
            );
            finding.inherited_checked_profile_policy = context.flaky_policy_inherited
                || (context.selected != reach.name
                    && context.retry_source.as_deref() == Some(reach.name));
            finding
        })
        .collect()
}

pub(super) fn retry_override_findings(
    reach: &Reach<'_>,
    index: usize,
    head: &str,
    retries: &Value,
    selector: &str,
    make: &Make<'_>,
) -> Vec<Weakening> {
    reach
        .contexts
        .iter()
        .filter(|context| {
            context
                .effective_override_retries
                .contains(&(reach.name.to_owned(), index))
        })
        .map(|context: &RetryContext| {
            let suffix = retry_context(reach, &context.selected, context.flaky_result.as_deref());
            let mut finding = make(
                format!("{head} retries = {retries}{suffix}"),
                retry_effect(
                    context.flaky_result.as_deref(),
                    &format!("the tests matching {selector}"),
                ),
            );
            finding.inherited_checked_profile_policy =
                context.flaky_policy_inherited || context.selected != reach.name;
            finding
        })
        .collect()
}
