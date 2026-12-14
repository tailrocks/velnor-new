// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::GenerateError;
use velnor_model::{MisePlatform, RepoFacts, ToolPin, ToolRequest};
use velnor_release::{
    ReleasePlan, ToolKeyRefusal, ZIGBUILD_TOOLS, accepted_keys, accepted_tool_key, is_exact_version,
};
use velnor_rust::{check_prebuilt_on, selected_pin};

fn applicable<'a>(
    pin: &'a ToolPin,
    platform: MisePlatform<'a>,
) -> impl Iterator<Item = &'a ToolRequest> {
    pin.requested
        .iter()
        .filter(move |request| request.applies_on(platform))
}

pub(crate) fn pin<'a>(
    facts: &'a RepoFacts,
    tool: &str,
    platform: MisePlatform<'_>,
) -> Result<&'a ToolPin, ToolKeyRefusal> {
    let tools = &facts.tools.tools;
    let key = accepted_tool_key(
        tool,
        tools
            .iter()
            .filter(|(_, pin)| applicable(pin, platform).next().is_some())
            .map(|(key, _)| key.as_str()),
    )?;
    tools.get(key).ok_or(ToolKeyRefusal::Missing)
}

fn locked_with_checksum(pin: &ToolPin, platform: MisePlatform<'_>) -> bool {
    let key = platform.lock_key();
    let requests: Vec<_> = applicable(pin, platform).collect();
    pin.locked_on(platform).is_ok_and(|rows| {
        !rows.is_empty()
            && rows.iter().all(|row| {
                row.prebuilt.contains(&key)
                    && row.checksummed.contains(&key)
                    && requests
                        .iter()
                        .any(|request| request.version == row.version)
            })
            && requests
                .iter()
                .all(|request| rows.iter().any(|row| row.version == request.version))
    })
}

fn ensure_exact(
    pin: &ToolPin,
    platform: MisePlatform<'_>,
    tool: &'static str,
    runner: &'static str,
) -> Result<(), GenerateError> {
    match applicable(pin, platform).find(|request| !is_exact_version(&request.version)) {
        Some(request) => Err(GenerateError::ReleaseToolVersionNotExact {
            tool,
            runner,
            version: request.version.clone(),
        }),
        None => Ok(()),
    }
}

fn refused(tool: &'static str, runner: &'static str, refusal: ToolKeyRefusal) -> GenerateError {
    match refusal {
        ToolKeyRefusal::Missing => GenerateError::ReleaseToolMissing { tool, runner },
        ToolKeyRefusal::NotAccepted => GenerateError::ReleaseToolKeyNotAccepted {
            tool,
            runner,
            keys: accepted_keys(tool),
        },
        ToolKeyRefusal::Repeated => GenerateError::ReleaseToolRepeated { tool, runner },
    }
}

pub(crate) fn check_release_tools(
    facts: &RepoFacts,
    plan: &ReleasePlan,
    lock: &[u8],
) -> Result<(), GenerateError> {
    let runners = plan.zigbuild_runners();
    let has_asset_tools = plan.assets.iter().any(|asset| !asset.tools.is_empty());
    if runners.is_empty() && !has_asset_tools {
        return Ok(());
    }
    if let Some(path) = facts.tools.lockfile_disabled.first() {
        return Err(GenerateError::ReleaseLockfileDisabled { path: path.clone() });
    }
    if runners.is_empty() {
        return Ok(());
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
            let found = match (selected.get(index), pin(facts, tool, platform)) {
                (Some(selected), Ok(top_level)) => {
                    ensure_exact(top_level, platform, tool, runner)?;
                    selected
                }
                (Some(selected), Err(ToolKeyRefusal::Missing)) => selected,
                (None, Ok(top_level)) => top_level,
                (_, Err(refusal)) => return Err(refused(tool, runner, refusal)),
            };
            ensure_exact(found, platform, tool, runner)?;
            if !locked_with_checksum(found, platform) {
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
