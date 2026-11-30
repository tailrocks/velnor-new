// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};
use velnor_model::{MisePlatform, RepoFacts, RepoPath, RepoView, ToolLock};
use velnor_release::{CARGO_ZIGBUILD_TOOL, ZIG_TOOL, ZigbuildToolsTask};
use velnor_rust::{MISE_LOCK, exact_release, parse_mise_lock_rows};

use crate::GenerateError;

const ROOT_CONFIG: RepoPath = RepoPath::from_static("mise.toml");

pub(super) fn check(
    view: &RepoView,
    facts: &RepoFacts,
    task: &ZigbuildToolsTask,
    runners: &[&'static str],
) -> Result<(), GenerateError> {
    let task = task.as_str();
    let config = tracked_table(view, &ROOT_CONFIG);
    let selected = config
        .as_ref()
        .and_then(|config| config.get("tasks"))
        .and_then(|tasks| tasks.get(task))
        .and_then(Value::as_table)
        .ok_or_else(|| GenerateError::ReleaseToolsTaskMissing {
            task: task.to_owned(),
        })?;
    let lock = tracked_table(view, &MISE_LOCK);
    let uses_bindings = lock
        .as_ref()
        .and_then(|lock| lock.get("lockfile_version"))
        .and_then(Value::as_integer)
        .is_some_and(|version| version > 0);
    for (tool, key, backend) in [
        ("zig", ZIG_TOOL, "core:zig"),
        ("cargo-zigbuild", CARGO_ZIGBUILD_TOOL, CARGO_ZIGBUILD_TOOL),
    ] {
        let version = selected
            .get("tools")
            .and_then(|tools| tools.get(key))
            .and_then(Value::as_str)
            .filter(|version| exact_release(version) == Some(*version))
            .ok_or_else(|| GenerateError::ReleaseTaskToolNotExact {
                task: task.to_owned(),
                tool: key,
            })?;
        let locked = lock
            .as_ref()
            .and_then(|lock| lock.get("tools"))
            .and_then(|tools| tools.get(key))
            .and_then(parse_mise_lock_rows)
            .unwrap_or_default();
        let row = selected_row(&locked, version, uses_bindings).filter(|row| {
            row.version == version && row.backend.as_deref().is_none_or(|value| value == backend)
        });
        for &runner in runners {
            let Some(platform) = MisePlatform::runner(runner) else {
                continue;
            };
            check_top_level(facts, key, version, platform, runner)?;
            if row.is_none_or(|row| !super::has_download(row, platform)) {
                return Err(GenerateError::ReleaseToolMissing { tool, runner });
            }
        }
    }
    Ok(())
}

fn check_top_level(
    facts: &RepoFacts,
    tool: &'static str,
    version: &str,
    platform: MisePlatform<'_>,
    runner: &'static str,
) -> Result<(), GenerateError> {
    for (name, pin) in &facts.tools.tools {
        let canonical = name.trim_start_matches("core:");
        if canonical
            .strip_prefix(tool)
            .is_some_and(|suffix| suffix.starts_with('[') && suffix.ends_with(']'))
        {
            return Err(GenerateError::ReleaseTaskToolHasOptions { tool, runner });
        }
        if canonical != tool || pin.requested.is_empty() {
            continue;
        }
        let supported = pin
            .requested
            .iter()
            .filter(|request| request.applies_on(platform));
        if supported.clone().next().is_none() {
            return Err(GenerateError::ReleaseTaskToolExcluded { tool, runner });
        }
        let exact = supported
            .clone()
            .filter(|request| request.version == version);
        if only(exact)
            .or_else(|| only(supported))
            .is_some_and(|request| !request.options.is_empty())
        {
            return Err(GenerateError::ReleaseTaskToolHasOptions { tool, runner });
        }
    }
    Ok(())
}

fn only<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let value = values.next()?;
    values.next().is_none().then_some(value)
}

fn selected_row<'a>(
    locked: &'a [ToolLock],
    version: &str,
    uses_bindings: bool,
) -> Option<&'a ToolLock> {
    let optionless = locked.iter().filter(|row| row.options.is_empty());
    if uses_bindings {
        let mut bound = optionless
            .clone()
            .filter(|row| row.specifiers.iter().any(|specifier| specifier == version));
        if let Some(row) = bound.next() {
            return bound.next().is_none().then_some(row);
        }
    }
    let legacy = optionless.filter(|row| {
        (!uses_bindings || row.specifiers.is_empty())
            && row
                .version
                .strip_prefix(['v', 'V'])
                .unwrap_or(&row.version)
                .starts_with(version)
    });
    only(legacy)
}

fn tracked_table(view: &RepoView, path: &RepoPath) -> Option<Table> {
    if !view.tracked_paths.contains(path)
        || view.symlinks.contains(path)
        || view.gitlinks.contains(path)
    {
        return None;
    }
    let bytes = view.files.get(path)?;
    toml::from_str(std::str::from_utf8(bytes).ok()?).ok()
}
