// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

const RUNNER_TEMP: &str = "${{ runner.temp }}";

fn action_name(step: &Value) -> Option<String> {
    let uses = step["uses"].as_str()?;
    Some(uses.trim().split('@').next()?.trim_end_matches('/').to_ascii_lowercase())
}

pub(crate) fn is_mise_action(step: &Value) -> bool {
    action_name(step).is_some_and(|name| name == "jdx/mise-action")
}

fn under_runner_temp(path: &str) -> bool {
    path == RUNNER_TEMP
        || path
            .strip_prefix(RUNNER_TEMP)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| rest.split('/').all(|segment| segment != ".."))
}

pub(crate) fn mise_reads_repository_config(step: &Value) -> bool {
    let isolated_by_directory = step["with"]["working_directory"].as_str().is_some_and(under_runner_temp);
    let isolated_by_env = step["env"]["MISE_NO_CONFIG"] == "1";
    !(isolated_by_directory || isolated_by_env)
}

const CONFIG_DIRECTORIES: [&str; 3] = [".config", ".mise", "mise"];

fn path_may_hold_mise_config(path: &str) -> bool {
    let path = path.trim();
    if path.starts_with(RUNNER_TEMP) {
        return !under_runner_temp(path);
    }
    let inside = path.strip_prefix("${{ github.workspace }}");
    let mut relative = inside.unwrap_or(path).trim_start_matches('/');
    while let Some(rest) = relative.strip_prefix("./") {
        relative = rest.trim_start_matches('/');
    }
    let outside = inside.is_none() && path.starts_with('/');
    let first = relative.split('/').next().unwrap_or_default();
    outside || relative.split('/').any(|segment| segment == "..") || matches!(first, "" | ".") || CONFIG_DIRECTORIES.contains(&first)
}

fn any_path_may_hold_mise_config(paths: &Value) -> bool {
    let text = paths.as_str().unwrap_or_default();
    paths.is_null() || text.trim().is_empty() || text.lines().map(|line| line.trim().trim_start_matches('!')).any(path_may_hold_mise_config)
}

pub(crate) fn may_bring_a_mise_config(step: &Value, leaves_alone: bool) -> bool {
    match action_name(step).as_deref() {
        Some("actions/checkout") => true,
        Some("actions/download-artifact") => any_path_may_hold_mise_config(&step["with"]["path"]),
        Some(name) if name.starts_with("actions/cache") => any_path_may_hold_mise_config(&step["with"]["path"]),
        Some(_) => false,
        None => !leaves_alone,
    }
}
