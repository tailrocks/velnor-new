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

pub(crate) fn is_checkout(step: &Value) -> bool {
    action_name(step).is_some_and(|name| name == "actions/checkout")
}

fn under_runner_temp(path: &str) -> bool {
    path == RUNNER_TEMP
        || path
            .strip_prefix(RUNNER_TEMP)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|rest| rest.split('/').all(|segment| segment != ".."))
}

/// The action runs `mise ls --json --current` in its working directory whatever `install` and `env` say (upstream
/// `src/index.ts` at the pinned SHA, and the oracle test), and that reads the repository `mise.toml` with its
/// `exec()` templates and sourced scripts. It reads nothing only when the working directory is outside the
/// repository (under `runner.temp`, with no `..`) or the step sets `MISE_NO_CONFIG` to exactly `"1"`.
pub(crate) fn mise_reads_repository_config(step: &Value) -> bool {
    let isolated_by_directory = step["with"]["working_directory"].as_str().is_some_and(under_runner_temp);
    let isolated_by_env = step["env"]["MISE_NO_CONFIG"] == "1";
    !(isolated_by_directory || isolated_by_env)
}
