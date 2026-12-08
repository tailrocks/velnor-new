#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -uo pipefail

if [ -z "${ALINT_PROBE_PINNED_PYTHON:-}" ]; then
  ALINT_PROBE_PINNED_PYTHON=1 exec mise exec python -- bash "${BASH_SOURCE[0]}" "$@"
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
PROBE="$ROOT/crates/velnor-ci/src/alint_line_cap_probe.rs"
LOG="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-line-cap-probe.log"
TRUSTED_DIR=""

cleanup() {
  rm -f "$PROBE" "$LOG"
  if [ -n "$TRUSTED_DIR" ]; then rm -rf "$TRUSTED_DIR"; fi
}
trap cleanup EXIT

cd "$ROOT" || exit 1

if command -v bun >/dev/null 2>&1; then
  bun test scripts/check-frozen-evidence.test.ts || exit 1
  bun run scripts/check-frozen-evidence.ts || exit 1
else
  echo "notice: skipping frozen-evidence checks because bun is not on PATH; follow up when velnor-gen supports tools for alint"
fi
python3 -m unittest scripts/test_private_names_guard.py scripts/test_private_names_spellings.py || exit 1
bash scripts/test-run-private-names-guard.sh || exit 1
if [ "${GITHUB_EVENT_NAME:-}" = pull_request ]; then
  BASE_SHA="$(python3 -I -c 'import json, os; print(json.load(open(os.environ["GITHUB_EVENT_PATH"]))["pull_request"]["base"]["sha"])')" || exit 1
  git cat-file -e "$BASE_SHA^{commit}" 2>/dev/null || git fetch --quiet --no-tags --depth=1 origin "$BASE_SHA" || exit 1
  TRUSTED_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/private-names-launcher.XXXXXX")" || exit 1
  TRUSTED_LAUNCHER="$TRUSTED_DIR/run-private-names-guard.sh"
  git show "$BASE_SHA:scripts/run-private-names-guard.sh" > "$TRUSTED_LAUNCHER" || exit 1
  bash "$TRUSTED_LAUNCHER" || exit 1
else
  bash scripts/run-private-names-guard.sh || exit 1
fi

for lines in 401 400; do
  rm -f "$PROBE"
  seq 1 "$lines" | sed 's/.*/const L_&: u32 = &;/' > "$PROBE" || exit 1
  rc=0
  alint --format github --config .alint.yml --fail-on-warning check . > "$LOG" 2>&1 || rc=$?
  sed 's/^::/probe output: /' "$LOG"
  if [ "$lines" -eq 401 ]; then
    if [ "$rc" -eq 0 ] || ! grep -q 'alint_line_cap_probe.rs' "$LOG"; then
      echo "::error::alint accepted a 401-line Rust file" >&2
      exit 1
    fi
  elif [ "$rc" -ne 0 ]; then
    echo "::error::alint rejected a 400-line Rust file" >&2
    exit 1
  fi
done

bash scripts/test-no-doctests-rule.sh || exit 1
bash scripts/test-no-absolute-local-paths-rule.sh || exit 1

rm -f "$PROBE"
