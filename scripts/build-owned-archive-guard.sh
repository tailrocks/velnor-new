#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repository="$(cd -- "$script_dir/.." && pwd -P)"
script_path="$script_dir/$(basename -- "${BASH_SOURCE[0]}")"
if [[ -z "${HOME:-}" || "$HOME" != /* ]]; then
  printf 'archive guard build: an absolute HOME is required to provision the pinned Rust\n' >&2
  exit 1
fi
home_root="$(cd -- "$HOME" && pwd -P)"
state_root="$repository/.velnor"
guard_state="$state_root/archive-guard"
guard_bin_dir="$guard_state/bin"
cache_root="$home_root/.cache"
build_root="$cache_root/velnor/archive-guard"
guard_target_root="$build_root/target"
guard_target=''
bootstrap_target=''
bootstrap_guard=''
build_tmp_root="$build_root/tmp"
run_tmp=''
mbx_root=''
temporary=''
cargo_home="$build_root/cargo-home"
source_cache=''
if [[ "$#" -ne 0 ]]; then
  [[ "$#" -eq 2 && "$1" == --source-cache ]] || { printf 'archive guard build: invalid arguments\n' >&2; exit 1; }
  source_cache="$2"
fi

mise_data="$build_root/mise-data"
mise_cache="$build_root/mise-cache"
mise_state="$build_root/mise-state"
mise_config="$build_root/mise-config"
rustup_home="$build_root/rustup-home"

fail() {
  printf 'archive guard build: %s\n' "$1" >&2
  exit 1
}

cleanup() {
  if [[ -n "$temporary" ]]; then
    rm -f -- "$temporary"
  fi
  if [[ -n "$run_tmp" ]]; then
    rm -rf -- "$run_tmp"
  fi
  if [[ -n "$mbx_root" ]]; then
    chmod -R u+w -- "$mbx_root" 2>/dev/null || true
    rm -rf -- "$mbx_root"
  fi
}

[[ "$script_path" == "$repository/scripts/build-owned-archive-guard.sh" ]] \
  || fail 'builder script is not the checkout-owned entrypoint'
if ! mise_bin="$(command -v mise)" || [[ "$mise_bin" != /* ]]; then
  fail 'mise is required to provision the pinned Rust'
fi
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
stat_identity() {
  if [[ "$(uname -s)" == Darwin ]]; then
    stat -f '%u %Lp' "$1"
  else
    stat -c '%u %a' "$1"
  fi
}

check_mise_executable() {
  local identity owner mode links directory physical owner_id
  [[ ! -L "$mise_bin" && -f "$mise_bin" && -x "$mise_bin" ]] \
    || fail 'Mise executable is missing or unsafe'
  if [[ "$(uname -s)" == Darwin ]]; then
    identity="$(stat -f '%u %Lp %l' "$mise_bin")" \
      || fail 'cannot inspect Mise executable'
  else
    identity="$(stat -c '%u %a %h' "$mise_bin")" \
      || fail 'cannot inspect Mise executable'
  fi
  read -r owner mode links <<<"$identity"
  owner_id="$(id -u)"
  [[ ("$owner" == "$owner_id" || "$owner" == 0) && "$mode" =~ ^[0-7]+$ \
    && "$links" == 1 ]] || fail 'Mise executable has untrusted provenance'
  (( (8#$mode & 022) == 0 )) || fail 'Mise executable is writable by others'
  directory="$(dirname -- "$mise_bin")"
  physical="$(cd -- "$directory" && pwd -P)" \
    || fail 'cannot inspect Mise executable directory'
  [[ "$physical/$(basename -- "$mise_bin")" == "$mise_bin" ]] \
    || fail 'Mise executable path contains a symlink'
  identity="$(stat_identity "$directory")" || fail 'cannot inspect Mise directory'
  read -r owner mode <<<"$identity"
  [[ ("$owner" == "$owner_id" || "$owner" == 0) && "$mode" =~ ^[0-7]+$ ]] \
    || fail 'Mise directory has untrusted ownership'
  (( (8#$mode & 022) == 0 )) || fail 'Mise directory is writable by others'
}

check_mise_executable

check_directory() {
  local path="$1" identity owner mode
  [[ ! -L "$path" && -d "$path" ]] || fail "unsafe build directory: $path"
  identity="$(stat_identity "$path")" || fail "cannot inspect build directory: $path"
  read -r owner mode <<<"$identity"
  [[ "$owner" == "$(id -u)" && "$mode" =~ ^[0-7]+$ ]] \
    || fail "build directory has untrusted ownership: $path"
  (( (8#$mode & 022) == 0 )) || fail "build directory is writable by others: $path"
}

check_safe_ancestor() {
  local path="$1" identity owner mode owner_id
  [[ ! -L "$path" && -d "$path" ]] \
    || fail "archive checkout ancestry is unsafe: $path"
  identity="$(stat_identity "$path")" \
    || fail "cannot inspect archive checkout ancestry: $path"
  read -r owner mode <<<"$identity"
  owner_id="$(id -u)"
  [[ ("$owner" == "$owner_id" || "$owner" == 0) && "$mode" =~ ^[0-7]+$ ]] \
    || fail "archive checkout ancestry has untrusted ownership: $path"
  if (( (8#$mode & 022) != 0 )); then
    if [[ "$owner" != 0 ]] || (( (8#$mode & 01000) == 0 )); then
      fail "archive checkout ancestry is writable by others: $path"
    fi
  fi
}

check_checkout_ancestry() {
  local ancestor
  check_directory "$repository"
  ancestor="$(dirname -- "$repository")"
  while :; do
    check_safe_ancestor "$ancestor"
    [[ "$ancestor" == / ]] && break
    ancestor="$(dirname -- "$ancestor")"
  done
}

check_source_checker() {
  local path="$repository/scripts/check-owned-archive-guard-sources.sh"
  local identity owner mode links size
  check_directory "$repository/scripts"
  [[ ! -L "$path" && -f "$path" ]] \
    || fail 'archive guard source checker is missing or unsafe'
  if [[ "$(uname -s)" == Darwin ]]; then
    identity="$(stat -f '%u %Lp %l %z' "$path")" \
      || fail 'cannot inspect archive guard source checker'
  else
    identity="$(stat -c '%u %a %h %s' "$path")" \
      || fail 'cannot inspect archive guard source checker'
  fi
  read -r owner mode links size <<<"$identity"
  [[ "$owner" == "$(id -u)" && "$mode" =~ ^[0-7]+$ && "$links" == 1 \
    && "$size" =~ ^[0-9]+$ ]] \
    || fail 'archive guard source checker has untrusted provenance'
  (( (8#$mode & 022) == 0 && 10#$size <= 16777216 )) \
    || fail 'archive guard source checker permissions or size are unsafe'
}

check_checkout_ancestry
check_source_checker
# shellcheck source=scripts/check-owned-archive-guard-sources.sh
source "$repository/scripts/check-owned-archive-guard-sources.sh"
validate_source_manifest
# shellcheck source=scripts/archive-guard-build-namespace.sh
source "$repository/scripts/archive-guard-build-namespace.sh"

check_config_file() {
  local path="$1" identity owner mode
  if [[ -L "$path" ]]; then
    fail "configuration path is a symlink: $path"
  fi
  if [[ -e "$path" ]]; then
    [[ -f "$path" ]] || fail "configuration is not a regular file: $path"
    identity="$(stat_identity "$path")" || fail "cannot inspect configuration: $path"
    read -r owner mode <<<"$identity"
    [[ "$owner" == "$(id -u)" && "$mode" =~ ^[0-7]+$ ]] \
      || fail "configuration has untrusted ownership: $path"
    (( (8#$mode & 022) == 0 )) || fail "configuration is writable by others: $path"
  fi
}

check_executable() {
  local path="$1" identity owner mode links
  [[ ! -L "$path" && -f "$path" && -x "$path" ]] \
    || fail "guard executable is missing or unsafe: $path"
  if [[ "$(uname -s)" == Darwin ]]; then
    identity="$(stat -f '%u %Lp %l' "$path")" \
      || fail "cannot inspect guard executable: $path"
  else
    identity="$(stat -c '%u %a %h' "$path")" \
      || fail "cannot inspect guard executable: $path"
  fi
  read -r owner mode links <<<"$identity"
  [[ "$owner" == "$(id -u)" && "$mode" =~ ^[0-7]+$ && "$links" == 1 ]] \
    || fail "guard executable has untrusted provenance: $path"
  (( (8#$mode & 022) == 0 && (8#$mode & 0111) != 0 )) \
    || fail "guard executable permissions are unsafe: $path"
}

check_cargo_output() {
  local path="$1" identity owner mode links
  [[ ! -L "$path" && -f "$path" && -x "$path" ]] \
    || fail "Cargo did not produce the guard executable: $path"
  if [[ "$(uname -s)" == Darwin ]]; then
    identity="$(stat -f '%u %Lp %l' "$path")" \
      || fail "cannot inspect Cargo output: $path"
  else
    identity="$(stat -c '%u %a %h' "$path")" \
      || fail "cannot inspect Cargo output: $path"
  fi
  read -r owner mode links <<<"$identity"
  [[ "$owner" == "$(id -u)" && "$mode" =~ ^[0-7]+$ && "$links" =~ ^[0-9]+$ ]] \
    || fail "Cargo output has untrusted provenance: $path"
  (( (8#$mode & 022) == 0 && (8#$mode & 0111) != 0 )) \
    || fail "Cargo output permissions are unsafe: $path"
}

check_external_build_inputs() {
  local ancestor="$1" config input
  while :; do
    for config in "$ancestor/.cargo/config" "$ancestor/.cargo/config.toml"; do
      if [[ -L "$ancestor/.cargo" || -L "$config" || -e "$config" ]]; then
        fail "Cargo configuration outside the checkout is forbidden: $config"
      fi
    done
    for input in "$ancestor/rust-toolchain" "$ancestor/rust-toolchain.toml"; do
      if [[ -L "$input" || -e "$input" ]]; then
        fail "Rust toolchain configuration outside the checkout is forbidden: $input"
      fi
    done
    [[ "$ancestor" == / ]] && break
    ancestor="$(dirname -- "$ancestor")"
  done
}

check_checkout_ancestry
validate_source_manifest
check_external_build_inputs "$(dirname -- "$repository")"
if [[ -L "$repository/.cargo" ]]; then
  fail 'checkout .cargo directory is a symlink'
fi
for input in \
  "$repository/.cargo/config" \
  "$repository/.cargo/config.toml" \
  "$repository/rust-toolchain" \
  "$repository/rust-toolchain.toml"; do
  check_config_file "$input"
done

if [[ -L "$state_root" ]]; then
  fail 'checkout .velnor directory is a symlink'
fi
for path in "$guard_state" "$guard_bin_dir" "$cache_root" "$cache_root/velnor" \
  "$build_root" "$guard_target_root" "$build_tmp_root" "$cargo_home" "$mise_data" \
  "$mise_cache" "$mise_state" "$mise_config" "$rustup_home"; do
  [[ ! -L "$path" ]] || fail "build path is a symlink: $path"
done
mkdir -p -- "$guard_bin_dir" "$guard_target_root" "$build_tmp_root" "$cargo_home" \
  "$mise_data" "$mise_cache" "$mise_state" "$mise_config" "$rustup_home"
chmod 700 "$guard_state" "$guard_bin_dir" "$build_root" "$guard_target_root" \
  "$build_tmp_root" "$cargo_home" "$mise_data" "$mise_cache" "$mise_state" "$mise_config" \
  "$rustup_home"
check_directory "$state_root"
check_directory "$guard_state"
check_directory "$guard_bin_dir"
check_directory "$home_root"
check_directory "$cache_root"
check_directory "$cache_root/velnor"
check_directory "$build_root"
check_directory "$guard_target_root"
check_directory "$build_tmp_root"
check_directory "$cargo_home"
check_directory "$mise_data"
check_directory "$mise_cache"
check_directory "$mise_state"
check_directory "$mise_config"
check_directory "$rustup_home"
for config in "$cargo_home/config" "$cargo_home/config.toml"; do
  if [[ -L "$config" || -e "$config" ]]; then
    fail "isolated Cargo configuration is forbidden: $config"
  fi
done
run_tmp="$(mktemp -d "$build_tmp_root/archive-guard.XXXXXX")"
chmod 700 "$run_tmp"
check_directory "$run_tmp"
# A fresh private mbx store per run keeps the guard build hermetic: no object
# from an earlier build or another checkout can reach its compiler output.
# mbx binds its session socket under TMPDIR, and macOS caps a socket path at 104 bytes,
# so mbx gets its own short private directory.
mbx_root="$(mktemp -d "$build_root/m.XXXXXX")"
chmod 700 "$mbx_root"
check_directory "$mbx_root"
mbx_store="$mbx_root/store"
mkdir -m 700 -- "$mbx_store"
check_directory "$mbx_store"
trap cleanup EXIT

offline=()
if [[ "${CARGO_NET_OFFLINE:-}" == true ]]; then
  offline=(--offline)
fi
if [[ -n "$source_cache" ]]; then
  [[ -n "${RUNNER_TEMP:-}" && "$RUNNER_TEMP" == /* && "$source_cache" == "$RUNNER_TEMP/velnor/cargo" ]] \
    || fail 'source cache must be the qualification-owned Cargo home'
  [[ "$(cd -- "$source_cache" && pwd -P)" == "$source_cache" ]] \
    || fail 'source cache is not canonical'
  check_directory "$source_cache"
  cargo_home="$run_tmp/cargo-home"
  mkdir -m 700 -- "$cargo_home"
  check_directory "$cargo_home"
  /usr/bin/env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin TMPDIR="$run_tmp" \
    /bin/bash "$repository/scripts/generator-release/cargo-source-handoff.sh" copy "$source_cache" "$cargo_home" \
    || fail 'source cache handoff was unsafe or incomplete'
  offline=(--offline)
fi

run_mise() {
  env -i \
    HOME="$HOME" \
    PATH="$(dirname -- "$mise_bin"):/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    MISE_DATA_DIR="$mise_data" \
    MISE_CACHE_DIR="$mise_cache" \
    MISE_STATE_DIR="$mise_state" \
    MISE_CONFIG_DIR="$mise_config" \
    MISE_CARGO_HOME="$cargo_home" \
    CARGO_HOME="$cargo_home" \
    CARGO_TARGET_DIR="$guard_target" \
    RUSTUP_HOME="$rustup_home" \
    MBX_CACHE_DIR="$mbx_store" \
    ${source_fingerprint:+VELNOR_ARCHIVE_GUARD_SOURCE_FINGERPRINT="$source_fingerprint"} \
    MISE_TRUSTED_CONFIG_PATHS="$repository" \
    TMPDIR="$mbx_root" \
    "$mise_bin" "$@"
}

validate_local_cargo_closure() {
  local package package_path tree_output tree_status
  tree_output="$(run_mise exec -- cargo tree --locked ${offline[@]+"${offline[@]}"} \
    --manifest-path "$repository/Cargo.toml" -p velnor-archive-guard \
    --edges normal,build --prefix none --format '{p}')"
  tree_status=$?
  if [[ "$tree_status" != 0 ]]; then
    fail 'cannot determine locked local Cargo dependency closure'
  fi
  while IFS= read -r package; do
    case "$package" in
      *" ("*")")
        package_path="${package##* (}"
        package_path="${package_path%)}"
        # Cargo annotates registry packages with labels such as
        # "(proc-macro)" and repeated nodes with "(*)". Accept only those
        # known non-path annotations; any unfamiliar form fails closed.
        case "$package_path" in
          /*)
            case "$package_path" in
              "$repository/crates/velnor-archive-guard"|\
                "$repository/crates/velnor-runner-image-manifest") ;;
              *) fail "local Cargo dependency is outside the source closure: $package_path" ;;
            esac
            ;;
          proc-macro|\*) ;;
          *)
            [[ "$package" == *" v"* && "$package" != *" ("* \
              && "$package" != *")"* ]] \
              || fail "unrecognized Cargo package identity: $package"
            ;;
        esac
        ;;
      *)
        [[ "$package" == *" v"* && "$package" != *" ("* \
          && "$package" != *")"* ]] \
          || fail "unrecognized Cargo package identity: $package"
        ;;
    esac
  done <<< "$tree_output"
}

cd -- "$repository"
expected_mise_version="$(< "$repository/.mise-version")"
policy_mise_version="$(awk '
  /^\[tools\]$/ { in_tools = 1; next }
  /^\[/ { in_tools = 0 }
  in_tools && $1 == "mise" && $2 == "=" {
    value = $3
    gsub(/\"/, "", value)
    print value
    count++
  }
  END { if (count != 1) exit 1 }
' "$repository/.velnor/version-policy.toml")" \
  || fail 'cannot read the version-policy Mise pin'
[[ "$expected_mise_version" == "$policy_mise_version" ]] \
  || fail 'Mise pin differs between .mise-version and version-policy.toml'
expected_rust_version="$(awk '
  /^\[tools\]$/ { in_tools = 1; next }
  /^\[/ { in_tools = 0 }
  in_tools && $1 == "rust" && $2 == "=" {
    value = $3
    gsub(/\"/, "", value)
    print value
    count++
  }
  END { if (count != 1) exit 1 }
' "$repository/.velnor/version-policy.toml")" \
  || fail 'cannot read the version-policy Rust pin'
mise_version="$(run_mise version)"
actual_mise_version="${mise_version%% *}"
[[ "$actual_mise_version" == "$expected_mise_version" ]] \
  || fail "Mise $actual_mise_version does not match pinned $expected_mise_version"
run_mise install rust mr-boxington
rustc_version="$(run_mise exec -- rustc --version)"
cargo_version="$(run_mise exec -- cargo --version)"
[[ "$rustc_version" == "rustc $expected_rust_version "* ]] || fail "unexpected compiler: $rustc_version"
[[ "$cargo_version" == "cargo $expected_rust_version "* ]] || fail "unexpected Cargo: $cargo_version"
# Every guard compile must go through the mise cargo wrapper that runs mbx.
cargo_path="$(run_mise exec -- sh -c 'command -v cargo')"
[[ "$cargo_path" == */command-wrappers/bin/cargo ]] \
  || fail "cargo is not the mbx command wrapper: $cargo_path"
bootstrap_target="$run_tmp/bootstrap-target"
mkdir -m 700 -- "$bootstrap_target"
check_directory "$bootstrap_target"
guard_target="$bootstrap_target"
validate_local_cargo_closure
run_mise exec -- cargo build --release --locked ${offline[@]+"${offline[@]}"} \
  --manifest-path "$repository/Cargo.toml" \
  -p velnor-archive-guard --bin velnor-archive-guard
bootstrap_guard="$bootstrap_target/release/velnor-archive-guard"
check_directory "$bootstrap_target/release"
check_cargo_output "$bootstrap_guard"
ARCHIVE_GUARD_BOOTSTRAP_BIN="$bootstrap_guard"
export ARCHIVE_GUARD_BOOTSTRAP_BIN
source_fingerprint="$(archive_guard_source_fingerprint)"
archive_guard_check_fingerprint "$bootstrap_guard" "$source_fingerprint"
target_identity="$(archive_guard_target_identity)"
guard_target="$guard_target_root/$source_fingerprint-$target_identity"
[[ ! -L "$guard_target" ]] || fail 'archive guard target namespace is a symlink'
mkdir -p -- "$guard_target"
chmod 700 "$guard_target"
check_directory "$guard_target"
for profile in "$guard_target/debug" "$guard_target/release"; do
  if [[ -e "$profile" || -L "$profile" ]]; then
    check_directory "$profile"
  fi
done
run_mise exec -- cargo build --release --locked ${offline[@]+"${offline[@]}"} \
  --manifest-path "$repository/Cargo.toml" \
  -p velnor-archive-guard --bin velnor-archive-guard
guard_cargo_output="$guard_target/release/velnor-archive-guard"
check_directory "$guard_target/release"
check_cargo_output "$guard_cargo_output"
archive_guard_check_fingerprint "$guard_cargo_output" "$source_fingerprint"
after_build_fingerprint="$(archive_guard_source_fingerprint)"
[[ "$after_build_fingerprint" == "$source_fingerprint" ]] \
  || fail 'archive guard sources changed during compilation'
guard_executable="$guard_bin_dir/velnor-archive-guard"
temporary="$(mktemp "$guard_bin_dir/.archive-guard.XXXXXX")"
cp "$guard_cargo_output" "$temporary"
chmod 755 "$temporary"
check_executable "$temporary"
archive_guard_check_fingerprint "$temporary" "$source_fingerprint"
before_install_fingerprint="$(archive_guard_source_fingerprint)"
[[ "$before_install_fingerprint" == "$source_fingerprint" ]] \
  || fail 'archive guard sources changed before installation'
mv -f "$temporary" "$guard_executable"
temporary=''
check_executable "$guard_executable"
archive_guard_check_fingerprint "$guard_executable" "$source_fingerprint"
