// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::TestResult;

pub(super) fn assert_locked_scope(script: &str) -> TestResult {
    let lines: Vec<_> = script.lines().collect();
    let launch = lines.last().ok_or("no scoped activation")?;
    let (manager, command) = launch.split_once(" -- ").ok_or("no manager boundary")?;
    let (trust, args) = manager.split_once(' ').ok_or("no manager arguments")?;
    assert_eq!(
        args.split_whitespace().collect::<Vec<_>>(),
        ["mise", "--cd", "\"$scope\"", "--locked", "exec", "--no-deps"],
        "locked exec must resolve tools from scope config, without positional tool requests"
    );
    assert_eq!(
        trust,
        r#"MISE_TRUSTED_CONFIG_PATHS="${MISE_TRUSTED_CONFIG_PATHS:+$MISE_TRUSTED_CONFIG_PATHS:}$scope""#
    );
    let (bash, rest) = command.split_once('\'').ok_or("no child program")?;
    let (child, forwarded) = rest.split_once('\'').ok_or("no child arguments")?;
    assert_eq!(bash.split_whitespace().collect::<Vec<_>>(), ["bash", "-eu", "-c"]);
    assert_eq!(
        child.split("; ").collect::<Vec<_>>(),
        [r#"cd -- "$GITHUB_WORKSPACE""#, r#"exec cargo zigbuild "$@""#]
    );
    assert_eq!(forwarded.split_whitespace().collect::<Vec<_>>(), ["--", "\"$@\""]);

    let find = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix));
    let scope = find("scope=").ok_or("no stable scope path")?;
    let owned = find("mkdir ").ok_or("scope is not acquired exclusively")?;
    let cleanup = find("trap ").ok_or("no cleanup after acquisition")?;
    let config = find("printf '[tools]").ok_or("no active config")?;
    let copy = find("cp ").ok_or("the checked lock was not copied")?;
    assert!(scope < owned && owned < cleanup && cleanup < config.min(copy));
    assert_eq!(lines.first(), Some(&"set -euo pipefail"));
    assert_eq!(lines[scope], r#"scope="$GITHUB_WORKSPACE/.velnor-zigbuild""#);
    assert_eq!(lines[owned].split_whitespace().collect::<Vec<_>>(), ["mkdir", "-m", "700", "--", "\"$scope\""]);
    assert_eq!(lines[cleanup], r#"trap 'rm -rf -- "$scope"' EXIT"#);
    let config = lines[config].strip_prefix("printf '").ok_or("no config template")?;
    assert_selected_tools(config)?;
    assert!(lines.contains(&r#"lock="$GITHUB_WORKSPACE/mise.lock""#));
    assert_eq!(lines[copy].split_whitespace().collect::<Vec<_>>(), ["cp", "--", "\"$lock\"", "\"$scope/mise.lock\""]);
    Ok(())
}

fn assert_selected_tools(config: &str) -> TestResult {
    let (template, rest) = config.split_once("' ").ok_or("no config arguments")?;
    let (inputs, output) = rest.split_once(" > ").ok_or("no config destination")?;
    assert_eq!(output, r#""$scope/mise.toml""#);
    assert_eq!(
        inputs.split_whitespace().collect::<Vec<_>>(),
        [r#""$VELNOR_ZIGBUILD_ZIG""#, r#""$zig""#, r#""$VELNOR_ZIGBUILD_CARGO""#, r#""$cargo_zigbuild""#]
    );
    let data = ["zig", "0.88.7", "aqua:rust-cross/cargo-zigbuild", "0.57.9"]
        .into_iter()
        .fold(template.replace("\\n", "\n"), |text, value| text.replacen("%s", value, 1));
    let parsed: toml::Table = toml::from_str(&data)?;
    let expected: toml::Table = toml::from_str(
        "[tools]\nzig = \"0.88.7\"\n\"aqua:rust-cross/cargo-zigbuild\" = \"0.57.9\"\n",
    )?;
    assert_eq!(parsed, expected);
    Ok(())
}
