// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{CARGO_ZIGBUILD_TOOL, ZIG_TOOL, ZigbuildToolsTask};

use crate::rules::Value;

const SCRIPT: &str = r#"set -euo pipefail
config="$GITHUB_WORKSPACE/mise.toml"
lock="$GITHUB_WORKSPACE/mise.lock"
test -f "$config"
test ! -L "$config"
test -f "$lock"
test ! -L "$lock"
version() {
  local raw value exact
  raw=$(mise --no-config --no-env --no-hooks config get --file "$config" "tasks.\"$VELNOR_ZIGBUILD_TASK\".tools.\"$1\"" && printf '.') || return 1
  value=${raw%$'\n.'}
  exact='^(0|[1-9][0-9]*)[.](0|[1-9][0-9]*)[.](0|[1-9][0-9]*)$'
  if [[ $raw == "$value" ]] || ! [[ $value =~ $exact ]]; then
    printf 'Expected a literal X.Y.Z version for %s in the selected mise task\n' "$1" >&2
    return 1
  fi
  printf '%s' "$value"
}
zig=$(version "$VELNOR_ZIGBUILD_ZIG")
cargo_zigbuild=$(version "$VELNOR_ZIGBUILD_CARGO")
scope="$GITHUB_WORKSPACE/.velnor-zigbuild"
test "${scope#*:}" = "$scope"
mkdir -m 700 -- "$scope"
trap 'rm -rf -- "$scope"' EXIT
printf '[tools]\n"%s" = "%s"\n"%s" = "%s"\n' "$VELNOR_ZIGBUILD_ZIG" "$zig" "$VELNOR_ZIGBUILD_CARGO" "$cargo_zigbuild" > "$scope/mise.toml"
cp -- "$lock" "$scope/mise.lock"
MISE_TRUSTED_CONFIG_PATHS="${MISE_TRUSTED_CONFIG_PATHS:+$MISE_TRUSTED_CONFIG_PATHS:}$scope" mise --cd "$scope" --locked exec --no-deps -- bash -eu -c 'cd -- "$GITHUB_WORKSPACE"; exec cargo zigbuild "$@"' -- "$@""#;

pub(super) fn scoped_command(
    task: &ZigbuildToolsTask,
    args: &str,
    env: &mut Vec<(String, Value)>,
) -> String {
    env.extend(
        [
            ("VELNOR_ZIGBUILD_TASK", task.as_str()),
            ("VELNOR_ZIGBUILD_ZIG", ZIG_TOOL),
            ("VELNOR_ZIGBUILD_CARGO", CARGO_ZIGBUILD_TOOL),
            ("VELNOR_ZIGBUILD", SCRIPT),
        ]
        .map(|(key, value)| (key.to_owned(), Value::Text(value.to_owned()))),
    );
    format!("bash -c \"$VELNOR_ZIGBUILD\" -- {args}")
}
