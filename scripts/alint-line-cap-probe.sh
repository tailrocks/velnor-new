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
LOG="${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-line-cap-probe.log"

TRUSTED_DIR="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/alint-probe-trusted.XXXXXX")" || exit 1
CANDIDATE_DIR="$TRUSTED_DIR/candidate"
VALIDATION_GIT_DIR="$TRUSTED_DIR/git"
PROBE="$CANDIDATE_DIR/crates/velnor-ci/src/alint_line_cap_probe.rs"

cleanup() {
  rm -f "$PROBE" "$LOG"
  rm -rf "$TRUSTED_DIR"
}
trap cleanup EXIT

cd "$ROOT" || exit 1

mkdir -p "$TRUSTED_DIR/mise" "$TRUSTED_DIR/home" "$CANDIDATE_DIR" || exit 1
: > "$TRUSTED_DIR/bunfig.toml"

GIT=/usr/bin/git
[ -x "$GIT" ] || GIT="$(command -v git)"
[ -x "$GIT" ] || exit 1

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
  "$GIT" cat-file -e "$BASE_SHA^{commit}" 2>/dev/null || "$GIT" fetch --quiet --no-tags --depth=1 origin "$BASE_SHA" || exit 1
  "$GIT" cat-file -e "$HEAD_SHA^{commit}" 2>/dev/null || "$GIT" fetch --quiet --no-tags --depth=1 origin "$HEAD_SHA" || exit 1
else
  HEAD_SHA="$("$GIT" rev-parse HEAD)" || exit 1
fi

ORIGINAL_COMMON_DIR="$("$GIT" rev-parse --path-format=absolute --git-common-dir)" || exit 1
LFS_STORAGE="$ORIGINAL_COMMON_DIR/lfs"
if configured_lfs="$("$GIT" config --local --path --get lfs.storage 2>/dev/null)"; then
  case "$configured_lfs" in
    /*) LFS_STORAGE="$configured_lfs" ;;
    *) LFS_STORAGE="$ORIGINAL_COMMON_DIR/$configured_lfs" ;;
  esac
fi
GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null "$GIT" init --bare --quiet "$VALIDATION_GIT_DIR" || exit 1
printf '%s/objects\n' "$ORIGINAL_COMMON_DIR" > "$VALIDATION_GIT_DIR/objects/info/alternates"
"$GIT" --git-dir="$VALIDATION_GIT_DIR" config core.bare false || exit 1
"$GIT" --git-dir="$VALIDATION_GIT_DIR" config core.worktree "$CANDIDATE_DIR" || exit 1
"$GIT" --git-dir="$VALIDATION_GIT_DIR" config lfs.storage "$LFS_STORAGE" || exit 1
"$GIT" --git-dir="$VALIDATION_GIT_DIR" update-ref --no-deref HEAD "$HEAD_SHA" || exit 1
printf 'gitdir: %s\n' "$VALIDATION_GIT_DIR" > "$CANDIDATE_DIR/.git"
GIT_DIR="$VALIDATION_GIT_DIR" GIT_WORK_TREE="$CANDIDATE_DIR" GIT_INDEX_FILE="$VALIDATION_GIT_DIR/index" "$GIT" read-tree "$HEAD_SHA" || exit 1

GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null /usr/bin/python3 -I -c 'import os, stat, subprocess, sys, tempfile
executable, git_dir, revision, destination = sys.argv[1:]
root = os.fsencode(destination)
listed = subprocess.run([executable, "--git-dir=" + git_dir, "ls-tree", "-r", "-z", "--full-tree", revision], check=True, stdout=subprocess.PIPE).stdout
entries = []
for record in listed.split(b"\0"):
    if not record:
        continue
    metadata, path = record.split(b"\t", 1)
    mode, kind, oid = metadata.split(b" ")
    if not path or path.startswith(b"/") or any(part in (b"", b".", b"..") for part in path.split(b"/")):
        raise SystemExit("invalid tree path")
    if (mode, kind) == (b"160000", b"commit"):
        entries.append((path, mode, None))
    elif kind == b"blob" and mode in (b"100644", b"100755", b"120000"):
        entries.append((path, mode, oid))
    else:
        raise SystemExit("unsupported tree entry")
with tempfile.TemporaryFile() as wanted:
    wanted.write(b"\n".join(oid for _, _, oid in entries if oid is not None) + b"\n")
    wanted.seek(0)
    process = subprocess.Popen([executable, "--git-dir=" + git_dir, "cat-file", "--batch"], stdin=wanted, stdout=subprocess.PIPE)
    with process:
        for path, mode, oid in entries:
            target = os.path.join(root, path)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            if oid is None:
                os.mkdir(target)
                continue
            header = process.stdout.readline().rstrip(b"\n").split(b" ")
            if len(header) != 3 or header[:2] != [oid, b"blob"]:
                raise SystemExit("missing blob")
            content = process.stdout.read(int(header[2]))
            if len(content) != int(header[2]) or process.stdout.read(1) != b"\n":
                raise SystemExit("truncated blob")
            if mode == b"120000":
                os.symlink(content, target)
            else:
                descriptor = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o755 if mode == b"100755" else 0o644)
                with os.fdopen(descriptor, "wb") as output:
                    output.write(content)
    if process.returncode:
        raise SystemExit("git cat-file failed")
expected = {path: mode for path, mode, _ in entries}
actual = {}
for directory, directories, files in os.walk(root):
    for name in directories + files:
        if directory == root and name == b".git":
            continue
        target = os.path.join(directory, name)
        path = os.path.relpath(target, root)
        mode = os.lstat(target).st_mode
        if stat.S_ISDIR(mode) and path not in expected:
            continue
        actual[path] = mode
if actual.keys() != expected.keys():
    raise SystemExit("materialized tree is incomplete")
for path, mode in expected.items():
    observed = os.lstat(os.path.join(root, path)).st_mode
    if mode == b"160000" and not stat.S_ISDIR(observed) or mode == b"120000" and not stat.S_ISLNK(observed) or mode in (b"100644", b"100755") and not stat.S_ISREG(observed):
        raise SystemExit("materialized tree has the wrong entry type")
' "$GIT" "$VALIDATION_GIT_DIR" "$HEAD_SHA" "$CANDIDATE_DIR" || exit 1

extract_base() {
  [ -n "$BASE_SHA" ] && "$GIT" cat-file -e "$BASE_SHA:$1" 2>/dev/null || return 1
  mkdir -p "$TRUSTED_DIR/$(dirname "$1")" && "$GIT" show "$BASE_SHA:$1" > "$TRUSTED_DIR/$1"
}

differs_from_base() {
  ! cmp -s "$TRUSTED_DIR/$1" "$CANDIDATE_DIR/$1"
}

TOOL_CONFIG_SHA="$BASE_SHA"
[ -n "$TOOL_CONFIG_SHA" ] || TOOL_CONFIG_SHA="$HEAD_SHA"
for config in mise.toml mise.lock; do
  if "$GIT" cat-file -e "$TOOL_CONFIG_SHA:$config" 2>/dev/null; then
    "$GIT" show "$TOOL_CONFIG_SHA:$config" > "$TRUSTED_DIR/mise/$config" || exit 1
  fi
done

BUN="" PYTHON="" ALINT=""
list_tools='for tool in bun python3 alint; do command -v "$tool"; done'
tools="$(cd "$TRUSTED_DIR/mise" && MISE_TRUSTED_CONFIG_PATHS="$TRUSTED_DIR/mise" MISE_AUTO_INSTALL=1 mise exec python bun github:tailrocks/alint -- bash -c "$list_tools")" || exit 1
{ read -r BUN && read -r PYTHON && read -r ALINT; } <<< "$tools"
if [ ! -x "$BUN" ] || [ ! -x "$PYTHON" ] || [ ! -x "$ALINT" ] || [ ! -x "$GIT" ]; then
  echo "::error::bun, python3, git and alint must resolve from the base revision's mise configuration" >&2
  exit 1
fi
TRUSTED_PATH="$(dirname "$BUN"):$(dirname "$PYTHON"):$(dirname "$GIT"):$(dirname "$ALINT"):/usr/bin:/bin"

trusted() {
  (cd "$TRUSTED_DIR" && env -i \
    HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    GIT_NO_REPLACE_OBJECTS=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GIT_DIR="$VALIDATION_GIT_DIR" GIT_WORK_TREE="$CANDIDATE_DIR" GIT_INDEX_FILE="$VALIDATION_GIT_DIR/index" \
    GITHUB_EVENT_NAME="${GITHUB_EVENT_NAME:-}" GITHUB_EVENT_PATH="${GITHUB_EVENT_PATH:-}" \
    RUNNER_TEMP="$TRUSTED_DIR" TMPDIR="$TRUSTED_DIR" ALINT="$ALINT" "$@")
}

candidate() {
  (cd "$CANDIDATE_DIR" && env -i \
    HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    GIT_NO_REPLACE_OBJECTS=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GITHUB_EVENT_NAME="${GITHUB_EVENT_NAME:-}" GITHUB_EVENT_PATH="${GITHUB_EVENT_PATH:-}" \
    RUNNER_TEMP="$TRUSTED_DIR" TMPDIR="$TRUSTED_DIR" ALINT="$ALINT" "$@")
}

run_checker() {
  trusted "$BUN" --config="$TRUSTED_DIR/bunfig.toml" --no-env-file run "$1" "$CANDIDATE_DIR"
}

run_guard() {
  (cd "$CANDIDATE_DIR" && env -i HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    GIT_NO_REPLACE_OBJECTS=1 GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
    GIT_DIR="$VALIDATION_GIT_DIR" GIT_WORK_TREE="$CANDIDATE_DIR" GIT_INDEX_FILE="$VALIDATION_GIT_DIR/index" \
    GITHUB_EVENT_NAME="${GITHUB_EVENT_NAME:-}" GITHUB_EVENT_PATH="${GITHUB_EVENT_PATH:-}" \
    TMPDIR="$TRUSTED_DIR" "$PYTHON" -I "$1")
}

run_alint() {
  (cd "$CANDIDATE_DIR" && env -i HOME="$TRUSTED_DIR/home" PATH="$TRUSTED_PATH" LC_ALL=C \
    TMPDIR="$TRUSTED_DIR" "$ALINT" --format github --config .alint.yml --fail-on-warning check .)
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

if extract_base "$PATH_RULE_TEST"; then
  trusted bash "$TRUSTED_DIR/$PATH_RULE_TEST" "$CANDIDATE_DIR/.alint.yml" || exit 1
fi

rc=0
run_alint > "$LOG" 2>&1 || rc=$?
cat "$LOG"
[ "$rc" -eq 0 ] || exit "$rc"

run_candidate_guard=0
if [ -z "$BASE_SHA" ]; then
  trusted bash "$CANDIDATE_DIR/$LAUNCHER" "$CANDIDATE_DIR" || exit 1
elif extract_base "$LAUNCHER"; then
  trusted bash "$TRUSTED_DIR/$LAUNCHER" "$CANDIDATE_DIR" || exit 1
else
  echo "::notice::base predates $LAUNCHER; running the trusted base guard, then the candidate guard"
  if extract_base "$GUARD" && extract_base "$HASHES"; then
    run_guard "$TRUSTED_DIR/$GUARD" || exit 1
    if differs_from_base "$GUARD" || differs_from_base "$HASHES"; then run_candidate_guard=1; fi
  else
    run_candidate_guard=1
  fi
fi

if [ "$run_candidate_checker" -eq 1 ]; then
  run_checker "$CANDIDATE_DIR/$CHECKER" || exit 1
fi
if [ "$run_candidate_guard" -eq 1 ]; then
  run_guard "$CANDIDATE_DIR/$GUARD" || exit 1
fi

rm -f "$CANDIDATE_DIR/.git"
candidate "$BUN" --config="$TRUSTED_DIR/bunfig.toml" --no-env-file test scripts/check-frozen-evidence.test.ts || exit 1
candidate "$PYTHON" -I -m unittest discover -s scripts -p 'test_private_names_*.py' || exit 1
candidate bash scripts/test-run-private-names-guard.sh || exit 1

mkdir -p "$(dirname "$PROBE")" || exit 1
for lines in 401 400; do
  rm -f "$PROBE"
  seq 1 "$lines" | sed 's/.*/const L_&: u32 = &;/' > "$PROBE" || exit 1
  rc=0
  run_alint > "$LOG" 2>&1 || rc=$?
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

candidate bash scripts/test-no-doctests-rule.sh || exit 1
candidate bash scripts/test-no-absolute-local-paths-rule.sh || exit 1

rm -f "$PROBE"
trusted "$GIT" reset --hard "$HEAD_SHA" || exit 1
trusted "$GIT" clean -fdx || exit 1
rc=0
run_alint > "$LOG" 2>&1 || rc=$?
cat "$LOG"
exit "$rc"
