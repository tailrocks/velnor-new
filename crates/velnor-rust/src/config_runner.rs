// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RunnerLabel, looks_github_hosted};

use crate::error::Reason;

pub(crate) fn label(key: &'static str, configured: String) -> Result<RunnerLabel, Reason> {
    RunnerLabel::new(configured.clone())
        .ok()
        .filter(|runner| !without_helper_build(runner.as_str()))
        .filter(crate::config_fork::expression_safe)
        .ok_or(Reason::InvalidValue {
            key,
            value: configured,
        })
}

pub(crate) fn cleanup(configured: Option<String>) -> Result<Option<RunnerLabel>, Reason> {
    configured
        .map(|label_text| label("cleanup_runner", label_text))
        .transpose()
}

pub(crate) fn gate(
    configured: Option<String>,
    runner: &RunnerLabel,
    hosted: Option<bool>,
) -> Result<RunnerLabel, Reason> {
    let Some(label_text) = configured else {
        return Ok(runner.clone());
    };
    let gate = label("gate_runner", label_text)?;
    if hosted == Some(false) && looks_github_hosted(gate.as_str()) {
        return Err(Reason::InvalidValue {
            key: "gate_runner",
            value: gate.as_str().to_owned(),
        });
    }
    Ok(gate)
}

fn without_helper_build(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    let Some(version) = label.strip_prefix("macos-") else {
        return label.starts_with("windows");
    };
    let major: u32 = version
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(u32::MAX);
    major <= 13 || version.ends_with("-large") || version.ends_with("-intel")
}
