// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(super) const FAKE_MISE: &str = r##"#!/usr/bin/env bash
set -euo pipefail

tool_state="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
rust_version="$(<"$tool_state/pinned-rust-version")"
private_root="$(cd -- "${HOME:?}" && pwd -P)/.cache/velnor/archive-guard"
for variable in MISE_DATA_DIR MISE_CACHE_DIR MISE_STATE_DIR MISE_CONFIG_DIR MISE_CARGO_HOME CARGO_HOME RUSTUP_HOME MBX_CACHE_DIR; do
  value="${!variable:-}"
  [[ "$value" == "$private_root/"* ]] \
    || { printf '%s escaped the private build namespace\n' "$variable" >&2; exit 98; }
  printf '%s=%s\n' "$variable" "$value" >>"$tool_state/mise-environments"
done
for variable in CARGO_TARGET_DIR TMPDIR; do
  value="${!variable:-}"
  if [[ -n "$value" ]]; then
    [[ "$value" == "$private_root/"* ]] \
      || { printf '%s escaped the private build namespace\n' "$variable" >&2; exit 98; }
    printf '%s=%s\n' "$variable" "$value" >>"$tool_state/mise-environments"
  fi
done
while [[ "${1:-}" == --* ]]; do shift; done
command_name="${1:-}"
[[ -n "$command_name" ]] || exit 2
shift

case "$command_name" in
  version)
    cat "$tool_state/pinned-mise-version"
    ;;
  install)
    [[ "${1:-}" == rust && "${2:-}" == mr-boxington ]]
    ;;
  exec)
    [[ "${1:-}" == -- ]] || exit 2
    shift
    tool="${1:-}"
    shift || true
    case "$tool" in
      sh)
        [[ "${1:-}" == -c && "${2:-}" == 'command -v cargo' ]] || exit 2
        printf '%s/command-wrappers/bin/cargo\n' "$tool_state"
        ;;
      rustc)
        if [[ "${1:-}" == --version ]]; then
          printf 'rustc %s (0123456789abcdef 2026-01-01)\n' "$rust_version"
        elif [[ "${1:-}" == -vV ]]; then
          printf 'rustc %s (0123456789abcdef 2026-01-01)\n' "$rust_version"
          printf 'binary: rustc\ncommit-hash: 0123456789abcdef\n'
          printf 'commit-date: 2026-01-01\nhost: x86_64-unknown-linux-gnu\n'
          printf 'release: %s\nLLVM version: 21.1.8\n' "$rust_version"
        else
          exit 2
        fi
        ;;
      cargo)
        case "${1:-}" in
          --version)
            printf 'cargo %s (abcdef0123456789 2026-01-01)\n' "$rust_version"
            ;;
          tree)
            manifest=''
            while (($#)); do
              if [[ "$1" == --manifest-path ]]; then
                shift
                manifest="${1:-}"
              fi
              shift
            done
            [[ -n "$manifest" ]] || exit 2
            checkout="$(dirname -- "$manifest")"
            printf 'velnor-archive-guard v0.1.0 (%s/crates/velnor-archive-guard)\n' \
              "$checkout"
            if [[ -e "$tool_state/unexpected-local-root" ]]; then
              printf 'velnor-unexpected-root v0.1.0 (%s/crates/velnor-unexpected-root)\n' \
                "$checkout"
            fi
            printf 'velnor-runner-image-manifest v0.1.0 (%s/crates/velnor-runner-image-manifest)\n' \
              "$checkout"
            ;;
          build)
            target="${CARGO_TARGET_DIR:?}"
            manifest=''
            while (($#)); do
              if [[ "$1" == --manifest-path ]]; then
                shift
                manifest="${1:-}"
              fi
              shift
            done
            [[ -n "$manifest" ]] || exit 2
            checkout="$(dirname -- "$manifest")"
            artifact="$target/release/velnor-archive-guard"
            mkdir -p -- "$(dirname -- "$artifact")"
            printf '%s\n' "$target" >>"$tool_state/build-targets"
            printf '%s\n' "${VELNOR_ARCHIVE_GUARD_SOURCE_FINGERPRINT-unset}" \
              >>"$tool_state/build-fingerprints"
            repository="$checkout"
            fingerprint="$("$tool_state/native-guard" source-fingerprint "$checkout")"
            cat >"$artifact" <<EOF
#!/usr/bin/env bash
case "\${1:-}" in
  --fingerprint) printf '%s\\n' '$fingerprint' ;;
  source-fingerprint) exec "$tool_state/native-guard" source-fingerprint "\${2:?}" ;;
  *) exit 2 ;;
esac
EOF
            chmod 755 "$artifact"
            ;;
          *) exit 2 ;;
        esac
        ;;
      *) exit 2 ;;
    esac
    ;;
  *) exit 2 ;;
esac
"##;
