#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -uo pipefail

if [ -z "${ALINT_PROBE_PINNED_PYTHON:-}" ]; then
  ALINT_PROBE_PINNED_PYTHON=1 exec mise exec python bun -- bash "${BASH_SOURCE[0]}" "$@"
fi

export GIT_NO_REPLACE_OBJECTS=1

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

if ! bun --version >/dev/null 2>&1; then
  echo "::error::bun is required for the frozen-evidence check and is not on PATH" >&2
  exit 1
fi

BASE_SHA=""
if [ "${GITHUB_EVENT_NAME:-}" = pull_request ]; then
  BASE_SHA="$(python3 -I -c 'import json, os; print(json.load(open(os.environ["GITHUB_EVENT_PATH"]))["pull_request"]["base"]["sha"])')" || exit 1
  git cat-file -e "$BASE_SHA^{commit}" 2>/dev/null || git fetch --quiet --no-tags --depth=1 origin "$BASE_SHA" || exit 1
fi
TRUSTED_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-probe-trusted.XXXXXX")" || exit 1

extract_base() {
  [ -n "$BASE_SHA" ] && git cat-file -e "$BASE_SHA:$1" 2>/dev/null || return 1
  mkdir -p "$TRUSTED_DIR/$(dirname "$1")" && git show "$BASE_SHA:$1" > "$TRUSTED_DIR/$1"
}

differs_from_base() {
  ! cmp -s "$TRUSTED_DIR/$1" "$1"
}

CHECKER=scripts/check-frozen-evidence.ts
GUARD=scripts/private-names-guard.py
HASHES=scripts/private-names-hashes.txt
LAUNCHER=scripts/run-private-names-guard.sh

if extract_base "$CHECKER"; then
  bun run "$TRUSTED_DIR/$CHECKER" || exit 1
  if differs_from_base "$CHECKER"; then bun run "$CHECKER" || exit 1; fi
else
  [ -z "$BASE_SHA" ] || echo "::notice::base predates $CHECKER; running the candidate checker, which derives the pins from the base evidence"
  bun run "$CHECKER" || exit 1
fi

if [ -z "$BASE_SHA" ]; then
  bash "$LAUNCHER" || exit 1
elif extract_base "$LAUNCHER"; then
  bash "$TRUSTED_DIR/$LAUNCHER" || exit 1
else
  echo "::notice::base predates $LAUNCHER; running the trusted base guard, then the candidate guard"
  if extract_base "$GUARD" && extract_base "$HASHES"; then
    python3 -I "$TRUSTED_DIR/$GUARD" || exit 1
    if differs_from_base "$GUARD" || differs_from_base "$HASHES"; then python3 -I "$GUARD" || exit 1; fi
  else
    python3 -I "$GUARD" || exit 1
  fi
fi

bun test scripts/check-frozen-evidence.test.ts || exit 1
python3 -m unittest scripts/test_private_names_guard.py scripts/test_private_names_spellings.py || exit 1
bash scripts/test-run-private-names-guard.sh || exit 1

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
