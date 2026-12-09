// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::{INSTALL_LAUNCHER, INSTALL_LAUNCHER_RUN, INSTALL_TOOLS, LAUNCHER, RESOLVE_TOOLS_RUN};

const WRITABLE_NAMES: [&str; 2] = ["MBX_CACHE_DIR", "MBX_SHARE_OUT_DIR"];
const SAFE_REFERENCES: [&str; 1] = ["\"$GITHUB_OUTPUT\""];
const RUNNER_TEMP: &str = "$RUNNER_TEMP/";
const WRITE_PREFIX: &str = "echo \"";
const WRITE_SUFFIX: &str = "\" >> \"$GITHUB_ENV\"";
const LAUNCHER_STEP_KEYS: [&str; 4] = ["name", "if", "run", "env"];

fn segment(text: &str) -> bool {
    !text.is_empty()
        && text != ".."
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

fn value_is_allowed(value: &str) -> bool {
    segment(value.strip_prefix(RUNNER_TEMP).unwrap_or(value)) && !value.contains("..")
}

pub(crate) fn env_write_is_allowed(run: &str) -> bool {
    run.strip_prefix(WRITE_PREFIX)
        .and_then(|rest| rest.strip_suffix(WRITE_SUFFIX))
        .and_then(|assignment| assignment.split_once('='))
        .is_some_and(|(name, value)| WRITABLE_NAMES.contains(&name) && value_is_allowed(value))
}

pub(crate) fn env_refusal(run: &str) -> Option<String> {
    if env_write_is_allowed(run) {
        return None;
    }
    let mut rest = run.to_owned();
    for reference in SAFE_REFERENCES {
        rest = rest.replace(reference, "");
    }
    (rest.to_ascii_uppercase().contains("GITHUB_") || rest.contains("${!"))
        .then(|| format!("a reference to the environment files: {}", run.chars().take(60).collect::<String>()))
}

fn env_is(step: &Value, expected: &[(&str, Option<&str>)]) -> bool {
    let Some(env) = step["env"].as_object() else { return false };
    env.len() == expected.len()
        && expected.iter().all(|(key, value)| {
            env.get(*key).is_some_and(|actual| match (value, actual.as_str()) {
                (Some(exact), Some(text)) => *exact == text,
                (None, Some(text)) => text.starts_with("${{ ") && text.ends_with(" }}") && !text.contains("secrets."),
                _ => false,
            })
        })
}

pub(crate) fn is_helper_integrity_step(step: &Value) -> bool {
    let Some(keys) = step.as_object() else { return false };
    if !keys.keys().all(|key| LAUNCHER_STEP_KEYS.contains(&key.as_str())) || !step["if"].is_null() && !step["if"].is_string() {
        return false;
    }
    match step["run"].as_str() {
        Some(RESOLVE_TOOLS_RUN) => {
            step["name"] == "Resolve released helper tools" && env_is(step, &[("VELNOR_HELPER_INSTALL_TOOLS", Some(INSTALL_TOOLS))])
        }
        Some(INSTALL_LAUNCHER_RUN) => {
            step["name"] == "Install the released helper launcher"
                && env_is(
                    step,
                    &[
                        ("VELNOR_HELPER_INSTALL_LAUNCHER", Some(INSTALL_LAUNCHER)),
                        ("VELNOR_HELPER_LAUNCHER", Some(LAUNCHER)),
                        ("VELNOR_HELPER_SHA256", None),
                    ],
                )
        }
        _ => false,
    }
}

#[test]
fn only_the_named_variables_with_plain_values_are_written() {
    for run in [
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx-release-tag\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_SHARE_OUT_DIR=0\" >> \"$GITHUB_ENV\"",
    ] {
        assert!(env_write_is_allowed(run), "{run}");
        assert_eq!(env_refusal(run), None, "{run}");
    }
    for run in [
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/../repo\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/a/b\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=/tmp/evil\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=a..b\" >> \"$GITHUB_ENV\"",
        "echo \"MBX_CACHE_DIR=$HOME\" >> \"$GITHUB_ENV\"",
        "echo \"HOME=work\" >> \"$GITHUB_ENV\"",
        "echo \"GIT_EXEC_PATH=work\" >> \"$GITHUB_ENV\"",
        "echo \"A=b\" >> \"$GITHUB_ENV\"",
        "echo \"PATH=/tmp/evil\" >> \"$GITHUB_ENV\"",
        "echo \"a=b\" >> \"$GITHUB_path\"",
        "echo \"MBX_CACHE_DIR=x\" >> \"$GITHUB_ENV\"; echo \"PATH=/x\" >> \"$GITHUB_ENV\"",
        "f=GITHUB_$(echo ENV); echo \"PATH=/x\" >> \"${!f}\"",
        "echo \"PATH=/x\" >> \"$GITHUB_${E:-EN}V\"",
        "echo \"PATH=/x\" >> \"${!E}\"",
    ] {
        assert!(!env_write_is_allowed(run), "{run}");
        assert!(env_refusal(run).is_some(), "{run}");
    }
    assert_eq!(env_refusal("echo \"hash=$X\" >> \"$GITHUB_OUTPUT\""), None);
    assert_eq!(env_refusal("mkdir x"), None);
}

#[test]
fn the_helper_integrity_steps_are_exempt_only_as_whole_steps() {
    let resolve = serde_json::json!({"name": "Resolve released helper tools", "run": RESOLVE_TOOLS_RUN, "env": {"VELNOR_HELPER_INSTALL_TOOLS": INSTALL_TOOLS}});
    assert!(is_helper_integrity_step(&resolve));
    let launcher = serde_json::json!({
        "name": "Install the released helper launcher", "run": INSTALL_LAUNCHER_RUN,
        "env": {"VELNOR_HELPER_INSTALL_LAUNCHER": INSTALL_LAUNCHER, "VELNOR_HELPER_LAUNCHER": LAUNCHER, "VELNOR_HELPER_SHA256": "${{ runner.os == 'Linux' && 'abc' }}"}
    });
    assert!(is_helper_integrity_step(&launcher));
    let mut cases = Vec::new();
    for (step, key, value) in [
        (&resolve, "VELNOR_HELPER_MKTEMP", "/tmp/evil"),
        (&resolve, "GIT_EXEC_PATH", "/tmp/evil"),
        (&launcher, "VELNOR_HELPER_MKDIR", "/tmp/evil"),
        (&launcher, "VELNOR_HELPER_CP", "/tmp/evil"),
        (&launcher, "BASH_ENV", "/tmp/evil"),
    ] {
        let mut changed = step.clone();
        changed["env"][key] = Value::String(value.to_owned());
        cases.push(changed);
    }
    for step in [&resolve, &launcher] {
        for (key, value) in [("working-directory", "tools"), ("shell", "bash"), ("continue-on-error", "true")] {
            let mut changed = step.clone();
            changed[key] = Value::String(value.to_owned());
            cases.push(changed);
        }
        let mut renamed = step.clone();
        renamed["name"] = Value::String("Another step".to_owned());
        cases.push(renamed);
    }
    let mut forged = launcher.clone();
    forged["env"]["VELNOR_HELPER_SHA256"] = Value::String("0000".to_owned());
    cases.push(forged);
    for case in cases {
        assert!(!is_helper_integrity_step(&case), "{case}");
    }
}
