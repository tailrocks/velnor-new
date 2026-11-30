// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::GenerateError;
use velnor_model::{MisePlatform, RepoFacts, RepoView, ToolLock, ToolPin};
use velnor_release::ReleasePlan;
use velnor_rust::check_prebuilt_on;

mod scoped;

pub(crate) const ZIGBUILD_TOOLS: [&str; 2] = ["zig", "cargo-zigbuild"];

pub(crate) fn pins<'a>(
    facts: &'a RepoFacts,
    tool: &str,
    platform: MisePlatform<'_>,
) -> Vec<&'a ToolPin> {
    facts
        .tools
        .tools
        .iter()
        .filter(|(key, pin)| {
            key.rsplit(['/', ':']).next() == Some(tool)
                && pin
                    .requested
                    .iter()
                    .any(|request| request.applies_on(platform))
        })
        .map(|(_, pin)| pin)
        .collect()
}

pub(crate) fn check_release_tools(
    view: &RepoView,
    facts: &RepoFacts,
    plan: &ReleasePlan,
) -> Result<(), GenerateError> {
    let runners = plan.zigbuild_runners();
    if runners.is_empty() {
        return Ok(());
    }
    if let Some(path) = facts.tools.lockfile_disabled.first() {
        return Err(GenerateError::ReleaseLockfileDisabled { path: path.clone() });
    }
    if let Some(task) = &plan.zigbuild_tools_task {
        scoped::check(view, facts, task, &runners)?;
    } else {
        check_top_level_pins(facts, &runners)?;
    }
    for runner in runners {
        if let Some(platform) = MisePlatform::runner(runner) {
            check_prebuilt_on(facts, platform, None, true)?;
        }
    }
    Ok(())
}

fn check_top_level_pins(facts: &RepoFacts, runners: &[&'static str]) -> Result<(), GenerateError> {
    for tool in ZIGBUILD_TOOLS {
        for &runner in runners {
            let Some(platform) = MisePlatform::runner(runner) else {
                continue;
            };
            let found = pins(facts, tool, platform);
            if found.is_empty() || !found.iter().all(|pin| has_locked_downloads(pin, platform)) {
                return Err(GenerateError::ReleaseToolMissing { tool, runner });
            }
        }
    }
    Ok(())
}

fn has_locked_downloads(pin: &ToolPin, platform: MisePlatform<'_>) -> bool {
    pin.locked_on(platform)
        .is_ok_and(|rows| !rows.is_empty() && rows.iter().all(|row| has_download(row, platform)))
}

fn has_download(row: &ToolLock, platform: MisePlatform<'_>) -> bool {
    let key = platform.lock_key();
    row.prebuilt.contains(&key) && row.checksummed.contains(&key)
}
