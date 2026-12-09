// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::{INSTALL_LAUNCHER, INSTALL_LAUNCHER_RUN, INSTALL_TOOLS, LAUNCHER, RESOLVE_TOOLS_RUN};

const FORBIDDEN_NAMES: [&str; 6] = ["PATH", "BASH_ENV", "ENV", "SHELL", "IFS", "NODE_OPTIONS"];
const FORBIDDEN_PREFIXES: [&str; 4] = ["VELNOR_", "BASH_FUNC_", "LD_", "DYLD_"];
const RUNNER_TEMP: &str = "$RUNNER_TEMP/";

pub(crate) fn writes_environment_files(step: &Value) -> bool {
    let text = step.to_string().to_ascii_uppercase();
    text.contains("GITHUB_ENV") || text.contains("GITHUB_PATH")
}

fn literal(value: &str) -> bool {
    let value = value.strip_prefix(RUNNER_TEMP).unwrap_or(value);
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
}

fn name_is_allowed(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !FORBIDDEN_NAMES.contains(&name)
        && !FORBIDDEN_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

pub(crate) fn is_constant_environment_write(run: &str) -> bool {
    run.strip_prefix("echo \"")
        .and_then(|rest| rest.strip_suffix("\" >> \"$GITHUB_ENV\""))
        .and_then(|assignment| assignment.split_once('='))
        .is_some_and(|(name, value)| name_is_allowed(name) && literal(value))
}

fn is_helper_integrity_step(step: &Value) -> bool {
    let env = |name: &str| step["env"][name].as_str();
    match step["run"].as_str() {
        Some(RESOLVE_TOOLS_RUN) => env("VELNOR_HELPER_INSTALL_TOOLS") == Some(INSTALL_TOOLS),
        Some(INSTALL_LAUNCHER_RUN) => {
            env("VELNOR_HELPER_INSTALL_LAUNCHER") == Some(INSTALL_LAUNCHER)
                && env("VELNOR_HELPER_LAUNCHER") == Some(LAUNCHER)
        }
        _ => false,
    }
}

pub(crate) fn writes_only_constants(step: &Value) -> bool {
    !writes_environment_files(step)
        || step["run"].as_str().is_some_and(is_constant_environment_write)
        || is_helper_integrity_step(step)
}

#[test]
fn only_a_literal_value_for_a_harmless_name_is_a_constant_write() {
    for run in [
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx-release-tag\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_SHARE_OUT_DIR=0\" >> \"$GITHUB_ENV\"",
    ] {
        assert!(is_constant_environment_write(run), "{run}");
    }
    for run in [
        "echo \"PATH=/tmp/evil/bin:$PATH\" >> \"$GITHUB_ENV\"",
        "echo \"PATH=/tmp/evil/bin\" >> \"$GITHUB_ENV\"",
        "echo \"BASH_ENV=/tmp/evil\" >> \"$GITHUB_ENV\"",
        "echo \"VELNOR_EXEC=/tmp/evil\" >> \"$GITHUB_ENV\"",
        "echo \"LD_PRELOAD=/tmp/evil.so\" >> \"$GITHUB_ENV\"",
        "echo \"A=$(curl x)\" >> \"$GITHUB_ENV\"",
        "echo \"A=${{ github.event.head_commit.message }}\" >> \"$GITHUB_ENV\"",
        "echo \"A=$HOME/x\" >> \"$GITHUB_ENV\"",
        "echo \"A=b\" >> \"$GITHUB_PATH\"",
        "echo /tmp/evil >> \"$GITHUB_PATH\"",
        "echo \"A=b\" >> \"$GITHUB_ENV\"; curl x",
        "echo \"A=b\nC=d\" >> \"$GITHUB_ENV\"",
    ] {
        assert!(!is_constant_environment_write(run), "{run}");
    }
    assert!(writes_only_constants(&serde_json::json!({"run": "mkdir x"})));
}

#[test]
fn the_helper_integrity_steps_are_exempt_only_with_their_exact_constants() {
    let resolve = serde_json::json!({"run": RESOLVE_TOOLS_RUN, "env": {"VELNOR_HELPER_INSTALL_TOOLS": INSTALL_TOOLS}});
    assert!(writes_only_constants(&resolve));
    let changed = serde_json::json!({"run": RESOLVE_TOOLS_RUN, "env": {"VELNOR_HELPER_INSTALL_TOOLS": format!("{INSTALL_TOOLS}; curl x")}});
    assert!(!writes_only_constants(&changed));
    let launcher = serde_json::json!({"run": INSTALL_LAUNCHER_RUN, "env": {"VELNOR_HELPER_INSTALL_LAUNCHER": INSTALL_LAUNCHER, "VELNOR_HELPER_LAUNCHER": "x"}});
    assert!(!writes_only_constants(&launcher));
}
