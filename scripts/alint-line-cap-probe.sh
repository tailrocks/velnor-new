#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -uo pipefail

export GIT_NO_REPLACE_OBJECTS=1

extract_pull_request_shas() {
  if [ -z "${GITHUB_EVENT_PATH:-}" ]; then
    echo "::error::GITHUB_EVENT_PATH is required for pull request verification" >&2
    return 1
  fi
  if [[ "$GITHUB_EVENT_PATH" != /* ]]; then
    echo "::error::the pull request event must have an absolute path" >&2
    return 1
  fi
  if [ ! -x /usr/bin/python3 ]; then
    echo "::error::/usr/bin/python3 is required to read the pull request event" >&2
    return 1
  fi
  /usr/bin/python3 -I -c 'import json, os, re
path = os.environ["GITHUB_EVENT_PATH"]
pattern = re.compile("^(?:[0-9a-f]{40}|[0-9a-f]{64})$")
try:
    with open(path, encoding="utf-8") as handle:
        event = json.load(handle)
except Exception:
    raise SystemExit(2)
pull = event.get("pull_request") if isinstance(event, dict) else None
base = pull.get("base") if isinstance(pull, dict) else None
base_sha = base.get("sha") if isinstance(base, dict) else None
if not isinstance(base_sha, str) or pattern.fullmatch(base_sha) is None:
    raise SystemExit(2)
head = pull.get("head") if isinstance(pull, dict) else None
head_sha = head.get("sha") if isinstance(head, dict) else None
if not isinstance(head_sha, str) or pattern.fullmatch(head_sha) is None:
    raise SystemExit(3)
print(base_sha)
print(head_sha)
'
}

if [ "${1:-}" = --print-pull-request-shas ]; then
  if [ "${GITHUB_EVENT_NAME:-}" != pull_request ]; then
    echo "::error::GITHUB_EVENT_NAME must be pull_request" >&2
    exit 1
  fi
  extract_pull_request_shas
  exit
fi

valid_sha() {
  case "$1" in
    *[!0-9a-f]*) return 1 ;;
  esac
  case "${#1}" in
    40|64) return 0 ;;
    *) return 1 ;;
  esac
}

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
PROBE="$ROOT/crates/velnor-ci/src/alint_line_cap_probe.rs"
LOG="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-line-cap-probe.log"

TRUSTED_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-probe-trusted.XXXXXX")" || exit 1

cleanup() {
  rm -f "$PROBE" "$LOG"
  rm -rf "$TRUSTED_DIR"
}
trap cleanup EXIT

cd "$ROOT" || exit 1

mkdir -p "$TRUSTED_DIR/mise" "$TRUSTED_DIR/home" || exit 1
: > "$TRUSTED_DIR/bunfig.toml"

BASE_SHA=""
HEAD_SHA=""
if [ "${GITHUB_EVENT_NAME:-}" = pull_request ]; then
  rc=0
  shas="$(extract_pull_request_shas)" || rc=$?
  if [ "$rc" -ne 0 ]; then
    if [ "$rc" -eq 3 ]; then
      echo "::error::the event has no valid pull request head sha" >&2
    else
      echo "::error::the event has no valid pull request base sha" >&2
    fi
    exit 1
  fi
  case "$shas" in
    *$'\n'*) ;;
    *) echo "::error::the event has no valid pull request head sha" >&2; exit 1 ;;
  esac
  BASE_SHA="${shas%%$'\n'*}"
  HEAD_SHA="${shas#*$'\n'}"
  if ! valid_sha "$BASE_SHA"; then
    echo "::error::the event has no valid pull request base sha" >&2
    exit 1
  fi
  if ! valid_sha "$HEAD_SHA"; then
    echo "::error::the event has no valid pull request head sha" >&2
    exit 1
  fi
  git cat-file -e "$BASE_SHA^{commit}" 2>/dev/null || git fetch --quiet --no-tags --depth=1 origin "$BASE_SHA" || exit 1
  git cat-file -e "$HEAD_SHA^{commit}" 2>/dev/null || git fetch --quiet --no-tags --depth=1 origin "$HEAD_SHA" || exit 1
fi

extract_base() {
  [ -n "$BASE_SHA" ] && git cat-file -e "$BASE_SHA:$1" 2>/dev/null || return 1
  mkdir -p "$TRUSTED_DIR/$(dirname "$1")" && git show "$BASE_SHA:$1" > "$TRUSTED_DIR/$1"
}

differs_from_base() {
  ! cmp -s "$TRUSTED_DIR/$1" "$1"
}

for config in mise.toml mise.lock; do
  if [ -n "$BASE_SHA" ]; then
    if git cat-file -e "$BASE_SHA:$config" 2>/dev/null; then git show "$BASE_SHA:$config" > "$TRUSTED_DIR/mise/$config" || exit 1; fi
  elif [ -e "$config" ]; then
    cp "$config" "$TRUSTED_DIR/mise/$config" || exit 1
  fi
done

BUN="" PYTHON="" ALINT=""
list_tools='for tool in bun python3 alint; do command -v "$tool"; done'
if [ -n "${ALINT_PROBE_TOOLS_FROM_PATH:-}" ]; then
  tools="$(bash -c "$list_tools")"
else
  tools="$(cd "$TRUSTED_DIR/mise" && MISE_TRUSTED_CONFIG_PATHS="$TRUSTED_DIR/mise" MISE_AUTO_INSTALL=1 mise exec python bun github:tailrocks/alint -- bash -c "$list_tools")" || exit 1
fi
{ read -r BUN && read -r PYTHON && read -r ALINT; } <<< "$tools"
GIT=/usr/bin/git
[ -x "$GIT" ] || GIT="$(command -v git)"
if [ ! -x "$BUN" ] || [ ! -x "$PYTHON" ] || [ ! -x "$ALINT" ] || [ ! -x "$GIT" ]; then
  echo "::error::bun, python3, git and alint must resolve from the base revision's mise configuration" >&2
  exit 1
fi
TRUSTED_PATH="$(dirname "$BUN"):$(dirname "$PYTHON"):$(dirname "$GIT"):$(dirname "$ALINT"):/usr/bin:/bin"

trusted() {
  (cd "$TRUSTED_DIR" && env -i \
    HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    GIT_NO_REPLACE_OBJECTS=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GITHUB_EVENT_NAME="${GITHUB_EVENT_NAME:-}" GITHUB_EVENT_PATH="${GITHUB_EVENT_PATH:-}" \
    RUNNER_TEMP="$TRUSTED_DIR" TMPDIR="$TRUSTED_DIR" ALINT="$ALINT" "$@")
}

run_checker() {
  if [ -n "$HEAD_SHA" ]; then
    trusted "$BUN" --config="$TRUSTED_DIR/bunfig.toml" --no-env-file run "$1" --head "$HEAD_SHA" "$ROOT"
  else
    trusted "$BUN" --config="$TRUSTED_DIR/bunfig.toml" --no-env-file run "$1" "$ROOT"
  fi
}

run_guard() {
  (cd "$ROOT" && env -i HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    GIT_NO_REPLACE_OBJECTS=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GITHUB_EVENT_NAME="${GITHUB_EVENT_NAME:-}" GITHUB_EVENT_PATH="${GITHUB_EVENT_PATH:-}" \
    TMPDIR="$TRUSTED_DIR" "$PYTHON" -I "$1")
}

CHECKER=scripts/check-frozen-evidence.ts
GUARD=scripts/private-names-guard.py
HASHES=scripts/private-names-hashes.txt
LAUNCHER=scripts/run-private-names-guard.sh
PATH_RULE_TEST=scripts/test-no-absolute-local-paths-rule.sh

run_candidate_checker=0
if extract_base "$CHECKER"; then
  run_checker "$TRUSTED_DIR/$CHECKER" || exit 1
  if differs_from_base "$CHECKER"; then run_candidate_checker=1; fi
else
  [ -z "$BASE_SHA" ] || echo "::notice::base predates $CHECKER; running the candidate checker, which derives the pins from the base evidence"
  run_candidate_checker=1
fi

run_candidate_guard=0
if [ -z "$BASE_SHA" ]; then
  trusted bash "$ROOT/$LAUNCHER" "$ROOT" || exit 1
elif extract_base "$LAUNCHER"; then
  trusted bash "$TRUSTED_DIR/$LAUNCHER" "$ROOT" || exit 1
else
  echo "::notice::base predates $LAUNCHER; running the trusted base guard, then the candidate guard"
  if extract_base "$GUARD" && extract_base "$HASHES"; then
    run_guard "$TRUSTED_DIR/$GUARD" || exit 1
    if differs_from_base "$GUARD" || differs_from_base "$HASHES"; then run_candidate_guard=1; fi
  else
    run_candidate_guard=1
  fi
fi

if extract_base "$PATH_RULE_TEST"; then
  trusted bash "$TRUSTED_DIR/$PATH_RULE_TEST" "$ROOT/.alint.yml" || exit 1
fi

if [ "$run_candidate_checker" -eq 1 ]; then
  run_checker "$ROOT/$CHECKER" || exit 1
fi
if [ "$run_candidate_guard" -eq 1 ]; then
  run_guard "$ROOT/$GUARD" || exit 1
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
