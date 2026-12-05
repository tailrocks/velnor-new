// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::GenerateError;
use velnor_model::{MisePlatform, RepoFacts, ToolPin, ToolRequest};
use velnor_release::{ReleasePlan, ZIGBUILD_TOOLS, is_exact_version};
use velnor_rust::{check_prebuilt_on, selected_pin};

fn applicable<'a>(
    pin: &'a ToolPin,
    platform: MisePlatform<'a>,
) -> impl Iterator<Item = &'a ToolRequest> {
    pin.requested
        .iter()
        .filter(move |request| request.applies_on(platform))
}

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
                && applicable(pin, platform).next().is_some()
        })
        .map(|(_, pin)| pin)
        .collect()
}

fn locked_with_checksum(pin: &ToolPin, platform: MisePlatform<'_>) -> bool {
    let key = platform.lock_key();
    let requests: Vec<_> = applicable(pin, platform).collect();
    pin.locked
        .iter()
        .filter(|row| {
            row.os
                .as_ref()
                .is_none_or(|filters| filters.iter().any(|filter| platform.matches(filter)))
        })
        .all(|row| {
            requests
                .iter()
                .any(|request| request.version == row.version)
        })
        && pin.locked_on(platform).is_ok_and(|rows| {
            !rows.is_empty()
                && rows
                    .iter()
                    .all(|row| row.prebuilt.contains(&key) && row.checksummed.contains(&key))
                && requests
                    .iter()
                    .all(|request| rows.iter().any(|row| row.version == request.version))
        })
}

pub(crate) fn check_release_tools(
    facts: &RepoFacts,
    plan: &ReleasePlan,
    lock: &[u8],
) -> Result<(), GenerateError> {
    let runners = plan.zigbuild_runners();
    if runners.is_empty() {
        return Ok(());
    }
    if let Some(path) = facts.tools.lockfile_disabled.first() {
        return Err(GenerateError::ReleaseLockfileDisabled { path: path.clone() });
    }
    let selected = plan
        .zigbuild_tools
        .iter()
        .flat_map(|selection| &selection.tools)
        .map(|tool| selected_pin(lock, &tool.key, &tool.version))
        .collect::<Result<Vec<_>, _>>()?;
    for (index, tool) in ZIGBUILD_TOOLS.into_iter().enumerate() {
        for &runner in &runners {
            let Some(platform) = MisePlatform::runner(runner) else {
                continue;
            };
            let found = selected
                .get(index)
                .map_or_else(|| pins(facts, tool, platform), |pin| vec![pin]);
            if let Some(request) = found
                .iter()
                .flat_map(|pin| applicable(pin, platform))
                .find(|request| !is_exact_version(&request.version))
            {
                return Err(GenerateError::ReleaseToolVersionNotExact {
                    tool,
                    runner,
                    version: request.version.clone(),
                });
            }
            if found.is_empty() || !found.iter().all(|pin| locked_with_checksum(pin, platform)) {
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
