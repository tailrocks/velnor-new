#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/private-names-policy-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT

fixture="$work/repo"
mkdir -p "$fixture/scripts"
cd "$fixture"
git init -q
git config user.email t@example.invalid
git config user.name t
cp "$repo/scripts/private-names-guard.py" "$repo/scripts/run-private-names-guard.sh" scripts/
python3 -I -c '
import importlib.util, sys
spec = importlib.util.spec_from_file_location("guard", sys.argv[1])
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)
print(guard.entry("zzplanted"))
' "$repo/scripts/private-names-guard.py" > scripts/private-names-hashes.txt
echo clean > clean.md
git add -A
git commit -q -m base
base="$(git rev-parse HEAD)"
git remote add origin "$fixture"

printf 'import sys\nsys.exit(0)\n' > scripts/private-names-guard.py
: > scripts/private-names-hashes.txt
echo zzplanted > leak.md
git add -A
git commit -q -m head
head="$(git rev-parse HEAD)"

printf '{"pull_request": {"base": {"sha": "%s"}}}\n' "$base" > "$work/event.json"

fails=0
expect() {
  local name="$1" want="$2"
  shift 2
  local got=0
  "$@" > /dev/null 2>&1 || got=$?
  if { [ "$want" = fail ] && [ "$got" -ne 0 ]; } || { [ "$want" = pass ] && [ "$got" -eq 0 ]; }; then
    echo "ok   $name ($want)"
  else
    echo "FAIL $name: expected $want, exit $got"
    fails=$((fails + 1))
  fi
}

expect pull_request_uses_the_base_policy fail env GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$work/event.json" bash scripts/run-private-names-guard.sh
printf 'exit 0\n' > scripts/run-private-names-guard.sh
git add scripts/run-private-names-guard.sh
git commit -q -m "candidate replaces launcher"
base_launcher="$work/base-run-private-names-guard.sh"
git show "$base:scripts/run-private-names-guard.sh" > "$base_launcher"
expect base_launcher_rejects_candidate_wrapper_bypass fail env GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$work/event.json" bash "$base_launcher"
if grep -Fq 'git show "$BASE_SHA:scripts/run-private-names-guard.sh" > "$TRUSTED_LAUNCHER"' "$repo/scripts/alint-line-cap-probe.sh" && grep -Fq 'bash "$TRUSTED_LAUNCHER"' "$repo/scripts/alint-line-cap-probe.sh"; then
  echo "ok   alint_probe_uses_base_launcher"
else
  echo "FAIL alint_probe_uses_base_launcher"
  fails=$((fails + 1))
fi
git reset -q --hard "$base"
: > scripts/private-names-hashes.txt
git commit -q -am emptied
base_empty="$(git rev-parse HEAD)"
python3 -I -c '
import importlib.util, sys
spec = importlib.util.spec_from_file_location("guard", sys.argv[1])
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)
print(guard.entry("zzplanted"))
' "$repo/scripts/private-names-guard.py" > scripts/private-names-hashes.txt
echo zzplanted > leak.md
git add -A
git commit -q -m "head adds a protected name"
printf '{"pull_request": {"base": {"sha": "%s"}}}\n' "$base_empty" > "$work/event-new-name.json"
expect new_name_in_the_head_list_applies_to_the_same_pull_request fail env GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$work/event-new-name.json" bash scripts/run-private-names-guard.sh
git reset -q --hard "$head"
expect weakened_head_policy_alone_is_silent pass env GITHUB_EVENT_NAME=push python3 -I scripts/private-names-guard.py
expect push_uses_the_checked_out_policy pass env GITHUB_EVENT_NAME=push bash scripts/run-private-names-guard.sh

real_python="$(command -v python3)"
mkdir -p "$work/bin"
cat > "$work/bin/python3" <<EOF
#!/usr/bin/env bash
if [ "\${1:-}" = -I ] && [[ "\${2:-}" == *private-names-guard.py ]]; then
  printf 'scan\n' >> "$work/scans"
fi
exec "$real_python" "\$@"
EOF
chmod +x "$work/bin/python3"
rm -f "$work/scans"
got=0
env PATH="$work/bin:$PATH" GITHUB_EVENT_NAME=push bash scripts/run-private-names-guard.sh >/dev/null 2>&1 || got=$?
if [ "$got" -eq 0 ] && [ "$(wc -l < "$work/scans" | tr -d ' ')" = 1 ]; then
  echo "ok   identical_policy_scans_once"
else
  echo "FAIL identical_policy_scans_once: exit $got, scans $(wc -l < "$work/scans" | tr -d ' ')"
  fails=$((fails + 1))
fi

probe_repo="$work/probe-base-without-launcher"
mkdir -p "$probe_repo/scripts" "$probe_repo/crates/velnor-ci/src" "$work/probe-bin"
cd "$probe_repo"
git init -q
git config user.email t@example.invalid
git config user.name t
cp "$repo/scripts/private-names-guard.py" scripts/
python3 -I -c '
import importlib.util, sys
spec = importlib.util.spec_from_file_location("guard", sys.argv[1])
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)
print(guard.entry("zzplanted"))
' "$repo/scripts/private-names-guard.py" > scripts/private-names-hashes.txt
git add scripts/private-names-guard.py scripts/private-names-hashes.txt
git commit -q -m "base before launcher"
probe_base="$(git rev-parse HEAD)"
cp "$repo/scripts/alint-line-cap-probe.sh" scripts/
printf 'exit 0\n' > scripts/run-alint-frozen-evidence.sh
printf 'exit 0\n' > scripts/test-run-private-names-guard.sh
printf 'exit 0\n' > scripts/test-no-doctests-rule.sh
printf 'exit 0\n' > scripts/test-no-absolute-local-paths-rule.sh
cat > scripts/test_private_names_guard.py <<'EOF'
import unittest


class ProbeFixture(unittest.TestCase):
    def test_fixture(self):
        self.assertTrue(True)
EOF
: > scripts/test_private_names_spellings.py
printf '{}\n' > .alint.yml
cat > "$work/probe-bin/alint" <<'EOF'
#!/usr/bin/env bash
lines="$(wc -l < crates/velnor-ci/src/alint_line_cap_probe.rs)"
if [ "$lines" -gt 400 ]; then
  echo "alint_line_cap_probe.rs exceeds limit"
  exit 1
fi
EOF
chmod +x "$work/probe-bin/alint"
git add -A
git commit -q -m "candidate runs probe"
printf '{"pull_request":{"base":{"sha":"%s"}}}\n' "$probe_base" > "$work/probe-event.json"
if ! env PATH="$work/probe-bin:$PATH" TMPDIR="$work" RUNNER_TEMP="$work" ALINT_PROBE_PINNED_PYTHON=1 GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$work/probe-event.json" bash scripts/alint-line-cap-probe.sh > "$work/probe.log" 2>&1; then
  cat "$work/probe.log"
  echo "FAIL probe_base_without_launcher"
  fails=$((fails + 1))
elif ! grep -q 'notice::base predates scripts/run-private-names-guard.sh' "$work/probe.log"; then
  cat "$work/probe.log"
  echo "FAIL probe_base_without_launcher: missing visible fallback notice"
  fails=$((fails + 1))
else
  echo "ok   probe_base_without_launcher"
fi
echo zzplanted > leak.md
git add leak.md
git commit -q -m "candidate adds a protected name"
if env PATH="$work/probe-bin:$PATH" TMPDIR="$work" RUNNER_TEMP="$work" ALINT_PROBE_PINNED_PYTHON=1 GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$work/probe-event.json" bash scripts/alint-line-cap-probe.sh > "$work/probe-finding.log" 2>&1; then
  echo "FAIL probe_base_guard_remains_enforced"
  fails=$((fails + 1))
elif ! grep -q 'notice::base predates scripts/run-private-names-guard.sh' "$work/probe-finding.log" || ! grep -q 'finding(s):' "$work/probe-finding.log"; then
  cat "$work/probe-finding.log"
  echo "FAIL probe_base_guard_remains_enforced: fallback did not report the protected name"
  fails=$((fails + 1))
else
  echo "ok   probe_base_guard_remains_enforced"
fi

if [ "$fails" -ne 0 ]; then
  echo "private-names policy fixtures: $fails failing"
  exit 1
fi
echo "private-names policy fixtures: OK"
