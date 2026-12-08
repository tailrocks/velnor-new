#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
workflow="$repo/.github/workflows/repository-checks.yml"

job_if() {
  awk '/^  pinned-generator:/ {on = 1; next} on && /^  [a-z-]+:/ {exit} on && /^    if: / {sub(/^    if: /, ""); print; exit}' "$workflow"
}

if [ -n "$(job_if)" ]; then
  printf 'pinned-generator selection must include every event and generator input\n' >&2
  exit 1
fi

if ! awk '/^  merge_group:$/ {found = 1} END {exit !found}' "$workflow"; then
  printf 'repository-checks must declare merge_group\n' >&2
  exit 1
fi

if ! awk '/^  pinned-generator:$/ {on = 1; next} on && /^  [a-z-]+:/ {exit} on && /runs-on: ubuntu-26\.04/ {found = 1} END {exit !found}' "$workflow"; then
  printf 'pinned-generator must use ubuntu-26.04\n' >&2
  exit 1
fi

printf 'pinned-generator runs for .config/nextest.toml changes and merge_group events\n'
