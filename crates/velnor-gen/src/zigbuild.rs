// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::GenerateError;
use velnor_model::{MisePlatform, RepoFacts, ToolPin};
use velnor_rust::check_prebuilt_on;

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
    facts: &RepoFacts,
    runners: &[&'static str],
) -> Result<(), GenerateError> {
    if runners.is_empty() {
        return Ok(());
    }
    if let Some(path) = facts.tools.lockfile_disabled.first() {
        return Err(GenerateError::ReleaseLockfileDisabled { path: path.clone() });
    }
    for tool in ZIGBUILD_TOOLS {
        for &runner in runners {
            let Some(platform) = MisePlatform::runner(runner) else {
                continue;
            };
            let found = pins(facts, tool, platform);
            let key = platform.lock_key();
            if found.is_empty()
                || found.iter().any(|pin| {
                    pin.locked_on(platform).map_or(true, |rows| {
                        rows.is_empty()
                            || rows.iter().any(|row| {
                                !row.prebuilt.contains(&key) || !row.checksummed.contains(&key)
                            })
                    })
                })
            {
                return Err(GenerateError::ReleaseToolMissing { tool, runner });
            }
        }
    }
    for runner in runners {
        if let Some(platform) = MisePlatform::runner(runner) {
            check_prebuilt_on(facts, platform, None, true)?;
        }
    }
    Ok(())
}
