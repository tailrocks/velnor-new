// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{CARGO_ZIGBUILD_TOOL, ZIG_TOOL, ZigbuildToolsTask};

use crate::rules::Value;

const SCRIPT: &str = r#"set -euo pipefail
config="$GITHUB_WORKSPACE/mise.toml"
test -f "$config"
test ! -L "$config"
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
scope_config="$GITHUB_WORKSPACE/mise.velnor-zigbuild.toml"
scope_lock="$GITHUB_WORKSPACE/mise.velnor-zigbuild.lock"
lock="$GITHUB_WORKSPACE/mise.lock"
test -f "$lock"
test ! -L "$lock"
tracked=$(git -C "$GITHUB_WORKSPACE" ls-files -- mise.velnor-zigbuild.toml mise.velnor-zigbuild.lock)
test -z "$tracked"
test ! -e "$scope_config"
test ! -L "$scope_config"
test ! -e "$scope_lock"
test ! -L "$scope_lock"
config_owned=false
lock_owned=false
cleanup() {
  if "$lock_owned"; then rm -f -- "$scope_lock"; fi
  if "$config_owned"; then rm -f -- "$scope_config"; fi
}
trap cleanup EXIT
set -o noclobber
exec 3> "$scope_config"
config_owned=true
exec 4> "$scope_lock"
lock_owned=true
printf '[tools]\nzig = "%s"\n"aqua:rust-cross/cargo-zigbuild" = "%s"\n' "$zig" "$cargo_zigbuild" >&3
cat "$lock" >&4
exec 3>&- 4>&-
export MISE_ENV=velnor-zigbuild
mise --locked exec --no-deps -- cargo zigbuild "$@""#;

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
