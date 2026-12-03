// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{MisePlatform, RunnerLabel, looks_github_hosted};

use crate::error::Reason;

fn lock_platform(runner: &RunnerLabel) -> Option<String> {
    MisePlatform::runner(runner.as_str()).map(MisePlatform::lock_key)
}

pub(crate) fn fork_runner(
    configured: Option<String>,
    runner: &RunnerLabel,
) -> Result<RunnerLabel, Reason> {
    let platform = lock_platform(runner);
    let Some(label) = configured else {
        return Ok(RunnerLabel::from_static(match platform.as_deref() {
            Some("linux-arm64") => "ubuntu-24.04-arm",
            Some("macos-arm64") => "macos-15",
            _ => "ubuntu-latest",
        }));
    };
    let invalid = || Reason::InvalidValue {
        key: "fork_runner",
        value: label.clone(),
    };
    let fork = RunnerLabel::new(label.clone()).map_err(|_| invalid())?;
    let compatible = match platform {
        Some(primary) => lock_platform(&fork).as_ref() == Some(&primary),
        None => lock_platform(&fork).as_deref() == Some("linux-x64"),
    };
    if looks_github_hosted(fork.as_str()) && compatible {
        Ok(fork)
    } else {
        Err(invalid())
    }
}

pub(crate) fn pr_runner(
    configured: Option<String>,
    runner: &RunnerLabel,
) -> Result<Option<RunnerLabel>, Reason> {
    let Some(label) = configured else {
        return Ok(None);
    };
    let invalid = || Reason::InvalidValue {
        key: "pr_runner",
        value: label.clone(),
    };
    let pr = RunnerLabel::new(label.clone()).map_err(|_| invalid())?;
    let same_pool = pr.as_str().eq_ignore_ascii_case(runner.as_str());
    let compatible = match lock_platform(runner) {
        Some(primary) => lock_platform(&pr).as_ref() == Some(&primary),
        None => false,
    };
    if expression_safe(&pr) && (same_pool || compatible) {
        Ok(Some(pr))
    } else {
        Err(invalid())
    }
}

pub(crate) fn expression_safe(runner: &RunnerLabel) -> bool {
    runner
        .as_str()
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
