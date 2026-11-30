// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::{DetectError, Reason};
use crate::mise::MISE_LOCK;
use crate::mise_lock::is_rustup_tool;
use crate::toml_file::table;
use std::collections::BTreeSet;
use velnor_model::{MisePlatform, RepoFacts, RepoPath};

pub(super) fn check_prebuilt(
    facts: &RepoFacts,
    only: Option<&BTreeSet<String>>,
) -> Result<(), DetectError> {
    let Some(platform) = MisePlatform::runner(facts.config.runner.as_str()) else {
        return Ok(());
    };
    check_prebuilt_on(facts, platform, only, false)
}

pub fn check_prebuilt_on(
    facts: &RepoFacts,
    platform: MisePlatform<'_>,
    only: Option<&BTreeSet<String>>,
    require_checksum: bool,
) -> Result<(), DetectError> {
    let key = platform.lock_key();
    for (name, pin) in &facts.tools.tools {
        if is_rustup_tool(name) || only.is_some_and(|wanted| !wanted.contains(name)) {
            continue;
        }
        let rows = pin.locked_on(platform).map_err(|value| {
            DetectError::invalid(
                &MISE_LOCK,
                Reason::InvalidValue {
                    key: "tools",
                    value: format!("{name}: {value}"),
                },
            )
        })?;
        let needed = pin
            .requested
            .iter()
            .any(|request| request.applies_on(platform));
        if needed
            && (rows.is_empty()
                || rows.iter().any(|row| {
                    !row.prebuilt.contains(&key)
                        || (require_checksum && !row.checksummed.contains(&key))
                }))
        {
            return Err(DetectError::ToolNotPrebuilt {
                tool: name.clone(),
                platform: key,
            });
        }
    }
    Ok(())
}

pub(super) fn disabled(config: &RepoPath, bytes: &[u8]) -> Option<RepoPath> {
    let parsed = table(bytes).ok()?;
    (parsed
        .get("settings")?
        .as_table()?
        .get("lockfile")?
        .as_bool()
        == Some(false))
    .then(|| config.clone())
}
