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

real_python="$(python3 -I -c 'import sys; print(sys.executable)')"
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

entry() {
  python3 -I -c '
import importlib.util, sys
spec = importlib.util.spec_from_file_location("guard", sys.argv[1])
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)
print(guard.entry(sys.argv[2]))
' "$repo/scripts/private-names-guard.py" "$1"
}

mkdir -p "$work/probe-bin"
real_bun="$(command -v bun)"
cat > "$work/probe-bin/alint" <<'EOF'
#!/usr/bin/env bash
probe=crates/velnor-ci/src/alint_line_cap_probe.rs
if [ -e "$probe" ]; then
  lines="$(wc -l < "$probe")"
  if [ "$lines" -eq 401 ]; then phase=401; else phase=400; fi
else
  lines=0
  phase=final
fi
if [ -f .gitattributes ] && grep -q '^hidden.md export-ignore$' .gitattributes && [ ! -f hidden.md ]; then
  echo 'committed export-ignore file is missing'
  exit 1
fi
if [ -e candidate-tests-ran ]; then marker=present; else marker=absent; fi
{
  printf 'phase=%s\n' "$phase"
  printf 'exe=%s\n' "$0"
  printf 'pwd=%s\n' "$PWD"
  printf 'policy=%s\n' "$(cat .alint.yml)"
  printf 'PATH=%s\n' "$PATH"
  printf 'HOME=%s\n' "$HOME"
  printf 'LC_ALL=%s\n' "$LC_ALL"
  printf 'TMPDIR=%s\n' "$TMPDIR"
  printf 'HOSTILE_ALINT_ENV=%s\n' "${HOSTILE_ALINT_ENV-unset}"
  printf 'GITHUB_PATH=%s\n' "${GITHUB_PATH-unset}"
  printf 'archive-candidate-marker=%s\n' "$marker"
} >> "__WORK__/alint-calls"
if [ "$phase" = final ] && grep -q 'pattern: spawning' .alint.yml; then
  mkdir -p "$TMPDIR/scripts"
  ln -sf /dev/null "$TMPDIR/scripts/run-private-names-guard.sh"
  : > "$TMPDIR/spawning-alint-ran"
fi
printf 'alint-%s\n' "$phase" >> "__WORK__/order"
if [ "$phase" = final ] && grep -q 'pattern: final-fail' .alint.yml; then
  echo "final-policy-failed"
  exit 1
fi
if [ "$lines" -gt 400 ]; then
  echo "alint_line_cap_probe.rs exceeds limit"
  exit 1
fi
EOF
printf '#!/bin/bash\nreal_bun=%q\n' "$real_bun" > "$work/probe-bin/bun"
cat >> "$work/probe-bin/bun" <<'EOF'
for arg in "$@"; do
  if [ "$arg" = "--eval" ]; then exec "$real_bun" "$@"; fi
  if [ "$arg" = run ]; then printf 'trusted-checker\n' >> "__WORK__/order"; fi
  if [ "$arg" = test ]; then printf 'early-bun\n' >> "__WORK__/order"; fi
done
printf '%s\n' "$*" >> "$(dirname "$0")/bun.log"
EOF
cat > "$work/probe-bin/mise" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
if [ "${1:-}" != exec ]; then
  exit 1
fi
shift
while [ $# -gt 0 ] && [ "$1" != -- ]; do
  shift
done
if [ "${1:-}" != -- ]; then
  exit 1
fi
shift
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
export PATH="$here:${PATH:-/usr/bin:/bin}"
exec "$@"
EOF
cat > "$work/shadow-template" <<'EOF'
#!/usr/bin/env bash
printf 'shadow-alint\n' >> "__WORK__/shadow-calls"
exit 0
EOF
expand_work() {
  for file in "$@"; do
    sed "s|__WORK__|$work|g" "$file" > "$file.expanded"
    mv "$file.expanded" "$file"
  done
}
expand_work "$work/probe-bin/alint" "$work/probe-bin/bun" "$work/shadow-template"
chmod +x "$work/probe-bin/alint" "$work/probe-bin/bun" "$work/probe-bin/mise"

probe_fixture() {
  local dir="$1" with_launcher="$2"
  mkdir -p "$dir/scripts" "$dir/crates/velnor-ci/src"
  cd "$dir"
  git init -q
  git config user.email t@example.invalid
  git config user.name t
  cp "$repo/scripts/private-names-guard.py" "$repo/scripts/check-frozen-evidence.ts" scripts/
  if [ "$with_launcher" = yes ]; then
    cp "$repo/scripts/run-private-names-guard.sh" scripts/
    head -n 2 scripts/run-private-names-guard.sh > "$work/launcher-with-log"
    printf 'printf '\''candidate-launcher\\n'\'' >> "__WORK__/order"\n' >> "$work/launcher-with-log"
    tail -n +3 scripts/run-private-names-guard.sh >> "$work/launcher-with-log"
    mv "$work/launcher-with-log" scripts/run-private-names-guard.sh
    expand_work scripts/run-private-names-guard.sh
  fi
  entry zzplanted > scripts/private-names-hashes.txt
  printf 'pattern: good\n' > .alint.yml
  cat > scripts/test-no-absolute-local-paths-rule.sh <<'EOF'
#!/usr/bin/env bash
printf 'trusted-path\n' >> "__WORK__/order"
grep -Eq 'pattern: (good|final-fail|spawning)' "$1" || { echo "path rule fixtures failed"; exit 1; }
EOF
  expand_work scripts/test-no-absolute-local-paths-rule.sh
  printf 'hidden.md export-ignore\n' > .gitattributes
  printf 'committed event-head file\n' > hidden.md
  git add -A
  git commit -q -m base
  probe_base="$(git rev-parse HEAD)"
  cp "$repo/scripts/alint-line-cap-probe.sh" scripts/
  printf 'exit 0\n' > scripts/test-run-private-names-guard.sh
  printf 'exit 0\n' > scripts/test-no-doctests-rule.sh
  printf 'exit 0\n' > scripts/test-no-absolute-local-paths-rule.sh
  : > scripts/check-frozen-evidence.test.ts
  : > scripts/test_private_names_spellings.py
  cat > scripts/test_private_names_guard.py <<'EOF'
import pathlib
import unittest


class ProbeFixture(unittest.TestCase):
    def test_fixture(self):
        pathlib.Path("candidate-tests-ran").write_text("")
EOF
  git add -A
  git commit -q -m "candidate runs probe"
  refresh_probe_event "$dir" "$probe_base"
}

refresh_probe_event() {
  local dir="$1" base="$2"
  printf '{"pull_request":{"base":{"sha":"%s"},"head":{"sha":"%s"}}}\n' "$base" "$(git -C "$dir" rev-parse HEAD)" > "$dir.event.json"
}

run_probe() {
  local dir="$1"
  shift
  (cd "$dir" && env PATH="$work/probe-bin:$PATH" TMPDIR="$work" RUNNER_TEMP="$work" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$dir.event.json" "$@" bash scripts/alint-line-cap-probe.sh)
}

run_probe_shadow() {
  local dir="$1"
  shift
  (cd "$dir" && env PATH="$work/shadow-bin:$work/probe-bin:$PATH" TMPDIR="$work" RUNNER_TEMP="$work" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$dir.event.json" GITHUB_PATH="$work/github-path" HOSTILE_ALINT_ENV=present "$@" bash scripts/alint-line-cap-probe.sh)
}

instrument_candidate_tests() {
  cat > scripts/test_private_names_guard.py <<'EOF'
import pathlib
import unittest


class ProbeFixture(unittest.TestCase):
    def test_fixture(self):
        pathlib.Path("candidate-tests-ran").write_text("")
        with pathlib.Path("__WORK__/order").open("a") as order:
            order.write("early-python\n")
EOF
  cat > scripts/test-run-private-names-guard.sh <<'EOF'
#!/usr/bin/env bash
printf 'early-shell\n' >> "__WORK__/order"
: > early-candidate-tests-ran
mkdir -p "__WORK__/shadow-bin"
cp "__WORK__/shadow-template" "__WORK__/shadow-bin/alint"
chmod +x "__WORK__/shadow-bin/alint"
printf '%s\n' "__WORK__/shadow-bin" >> "${GITHUB_PATH:-/dev/null}"
exit 0
EOF
  cat > scripts/test-no-doctests-rule.sh <<'EOF'
#!/usr/bin/env bash
printf 'late-doctests\n' >> "__WORK__/order"
: > late-doctests-ran
exit 0
EOF
  cat > scripts/test-no-absolute-local-paths-rule.sh <<'EOF'
#!/usr/bin/env bash
printf 'late-path\n' >> "__WORK__/order"
: > late-path-ran
exit 0
EOF
  expand_work scripts/test_private_names_guard.py scripts/test-run-private-names-guard.sh scripts/test-no-doctests-rule.sh scripts/test-no-absolute-local-paths-rule.sh
}

probe_repo="$work/probe-base-without-launcher"
probe_fixture "$probe_repo" no
if ! run_probe "$probe_repo" > "$work/probe.log" 2>&1; then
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
cd "$probe_repo"
echo zzplanted > leak.md
git add leak.md
git commit -q -m "candidate adds a protected name"
refresh_probe_event "$probe_repo" "$probe_base"
if run_probe "$probe_repo" > "$work/probe-finding.log" 2>&1; then
  echo "FAIL probe_base_guard_remains_enforced"
  fails=$((fails + 1))
elif ! grep -q 'finding(s):' "$work/probe-finding.log"; then
  cat "$work/probe-finding.log"
  echo "FAIL probe_base_guard_remains_enforced: fallback did not report the protected name"
  fails=$((fails + 1))
else
  echo "ok   probe_base_guard_remains_enforced"
fi
git reset -q --hard HEAD~1
entry zzother > scripts/private-names-hashes.txt
echo zzother > leak.md
git add -A
git commit -q -m "candidate list adds a protected name"
refresh_probe_event "$probe_repo" "$probe_base"
if run_probe "$probe_repo" > "$work/probe-candidate.log" 2>&1; then
  echo "FAIL probe_bootstrap_applies_the_candidate_policy"
  fails=$((fails + 1))
elif ! grep -q 'finding(s):' "$work/probe-candidate.log"; then
  cat "$work/probe-candidate.log"
  echo "FAIL probe_bootstrap_applies_the_candidate_policy: candidate guard did not report its own name"
  fails=$((fails + 1))
else
  echo "ok   probe_bootstrap_applies_the_candidate_policy"
fi

launcher_repo="$work/probe-base-with-launcher"
probe_fixture "$launcher_repo" yes
cd "$launcher_repo"
printf 'exit 0\n' > scripts/run-private-names-guard.sh
echo zzplanted > leak.md
git add -A
git commit -q -m "candidate disables the launcher and plants a name"
refresh_probe_event "$launcher_repo" "$probe_base"
rm -f candidate-tests-ran
if run_probe "$launcher_repo" > "$work/probe-launcher.log" 2>&1; then
  echo "FAIL probe_runs_the_base_launcher"
  fails=$((fails + 1))
elif ! grep -q 'finding(s):' "$work/probe-launcher.log"; then
  cat "$work/probe-launcher.log"
  echo "FAIL probe_runs_the_base_launcher: base policy did not report the protected name"
  fails=$((fails + 1))
elif [ -e candidate-tests-ran ]; then
  echo "FAIL probe_runs_the_base_launcher: candidate tests ran before the trusted checks"
  fails=$((fails + 1))
else
  echo "ok   probe_runs_the_base_launcher_before_candidate_code"
fi

git rm -q -f leak.md
rm -f candidate-tests-ran "$work/alint-calls" "$work/shadow-calls"
git replace "$(git rev-parse HEAD~1)" HEAD
if run_probe "$launcher_repo" > "$work/probe-replace.log" 2>&1; then
  echo "FAIL probe_ignores_replace_refs"
  fails=$((fails + 1))
elif ! grep -q 'finding(s):' "$work/probe-replace.log"; then
  cat "$work/probe-replace.log"
  echo "FAIL probe_ignores_replace_refs: expected the committed private-name finding"
  fails=$((fails + 1))
elif [ -e candidate-tests-ran ] || [ -e "$work/shadow-calls" ]; then
  echo "FAIL probe_ignores_replace_refs: candidate tests or shadow Alint ran"
  fails=$((fails + 1))
else
  echo "ok   probe_ignores_replace_refs"
fi
git replace -d "$(git rev-parse HEAD~1)" >/dev/null

git reset -q --hard HEAD~1
refresh_probe_event "$launcher_repo" "$probe_base"
: > "$work/probe-bin/bun.log"
if ! run_probe "$launcher_repo" > "$work/probe-trusted-checker.log" 2>&1; then
  cat "$work/probe-trusted-checker.log"
  echo "FAIL probe_runs_the_checker_from_the_base"
  fails=$((fails + 1))
elif ! grep -q 'run .*alint-probe-trusted.*/scripts/check-frozen-evidence.ts' "$work/probe-bin/bun.log"; then
  cat "$work/probe-bin/bun.log"
  echo "FAIL probe_runs_the_checker_from_the_base: the checker did not run from the extracted base copy"
  fails=$((fails + 1))
else
  echo "ok   probe_runs_the_checker_from_the_base"
fi

mkdir -p "$work/nobun-bin"
ln -sf "$work/probe-bin/alint" "$work/nobun-bin/alint"
ln -sf "$(command -v python3)" "$work/nobun-bin/python3"
cp "$work/probe-bin/mise" "$work/nobun-bin/mise"
if run_probe "$launcher_repo" PATH="$work/nobun-bin:/usr/bin:/bin" > "$work/probe-no-bun.log" 2>&1 || ! grep -q 'must resolve from the base' "$work/probe-no-bun.log"; then
  echo "FAIL probe_fails_closed_without_bun"
  fails=$((fails + 1))
else
  echo "ok   probe_fails_closed_without_bun"
fi

printf '{"action":"synchronize","pull_request":{"state":"open","base":{"sha":17}}}\n' > "$work/malformed.event.json"
if run_probe "$launcher_repo" GITHUB_EVENT_PATH="$work/malformed.event.json" > "$work/probe-malformed.log" 2>&1 || ! grep -q 'the event has no valid pull request base sha' "$work/probe-malformed.log"; then
  echo "FAIL probe_fails_closed_on_an_invalid_base_sha"
  fails=$((fails + 1))
else
  echo "ok   probe_fails_closed_on_an_invalid_base_sha"
fi

cd "$work"
rule_repo="$work/probe-neutered-pattern"
probe_fixture "$rule_repo" no
cd "$rule_repo"
printf 'pattern: nothing\n' > .alint.yml
git add -A
git commit -q -m "candidate neuters the pattern and replaces the fixtures"
refresh_probe_event "$rule_repo" "$probe_base"
git show HEAD~1:.alint.yml > .alint.yml
git add .alint.yml
rm -f candidate-tests-ran "$work/alint-calls"
if run_probe "$rule_repo" > "$work/probe-rule.log" 2>&1 || ! grep -q 'path rule fixtures failed' "$work/probe-rule.log"; then
  echo "FAIL probe_runs_the_base_path_rule_fixtures_against_the_candidate_config"
  fails=$((fails + 1))
elif [ -e candidate-tests-ran ] || [ -e "$work/alint-calls" ]; then
  echo "FAIL probe_runs_the_base_path_rule_fixtures_against_the_candidate_config: candidate tests or Alint ran"
  fails=$((fails + 1))
else
  echo "ok   probe_runs_the_base_path_rule_fixtures_against_the_candidate_config"
fi

positive_repo="$work/probe-clean-event-head"
probe_fixture "$positive_repo" yes
cd "$positive_repo"
printf 'pattern: outer-hostile\n' > .alint.yml
echo zzplanted > outer-leak.md
git add .alint.yml outer-leak.md
instrument_candidate_tests
git reset -q -- .alint.yml outer-leak.md
git add scripts
git commit -q -m "candidate tests are part of the event head"
refresh_probe_event "$positive_repo" "$probe_base"
: > "$work/order"
: > "$work/alint-calls"
rm -f "$work/shadow-calls"
if ! run_probe_shadow "$positive_repo" > "$work/probe-positive.log" 2>&1; then
  cat "$work/probe-positive.log"
  echo "FAIL probe_clean_event_head_is_isolated_from_the_outer_checkout"
  fails=$((fails + 1))
else
  expected_order="$work/expected-order"
  printf '%s\n' trusted-checker trusted-path candidate-launcher alint-final early-bun early-python early-shell alint-401 alint-400 late-doctests late-path alint-final > "$expected_order"
  if ! cmp -s "$expected_order" "$work/order"; then
    cat "$work/order"
    echo "FAIL probe_candidate_and_alint_order"
    fails=$((fails + 1))
  elif [ "$(grep -c '^exe=' "$work/alint-calls")" -ne 4 ] || [ "$(grep -c '^exe=.*/probe-bin/alint$' "$work/alint-calls")" -ne 4 ]; then
    cat "$work/alint-calls"
    echo "FAIL probe_absolute_alint_invocations"
    fails=$((fails + 1))
  elif [ "$(grep -c '^pwd=.*/candidate$' "$work/alint-calls")" -ne 4 ] || [ "$(grep -c '^policy=pattern: good$' "$work/alint-calls")" -ne 4 ] || [ "$(grep -c '^archive-candidate-marker=absent$' "$work/alint-calls")" -ne 2 ] || [ "$(grep -c '^archive-candidate-marker=present$' "$work/alint-calls")" -ne 2 ]; then
    cat "$work/alint-calls"
    echo "FAIL probe_alint_uses_archived_event_head"
    fails=$((fails + 1))
  elif [ "$(grep -c '^LC_ALL=C$' "$work/alint-calls")" -ne 4 ] || [ "$(grep -c '^HOSTILE_ALINT_ENV=unset$' "$work/alint-calls")" -ne 4 ] || [ "$(grep -c '^GITHUB_PATH=unset$' "$work/alint-calls")" -ne 4 ] || grep -q 'shadow-bin' "$work/alint-calls"; then
    cat "$work/alint-calls"
    echo "FAIL probe_alint_environment_is_scrubbed"
    fails=$((fails + 1))
  elif [ -e "$work/shadow-calls" ]; then
    echo "FAIL probe_shadow_alint_never_runs"
    fails=$((fails + 1))
  else
    echo "ok   probe_clean_event_head_and_absolute_alint_order"
  fi
fi

final_repo="$work/probe-final-policy-failure"
probe_fixture "$final_repo" yes
cd "$final_repo"
printf 'pattern: final-fail\n' > .alint.yml
git add .alint.yml
git commit -q -m "candidate final policy fails"
refresh_probe_event "$final_repo" "$probe_base"
instrument_candidate_tests
git add scripts
git commit -q -m "candidate tests are part of the event head"
refresh_probe_event "$final_repo" "$probe_base"
: > "$work/order"
: > "$work/alint-calls"
rm -f "$work/shadow-calls"
if run_probe_shadow "$final_repo" > "$work/probe-final-failure.log" 2>&1; then
  echo "FAIL probe_final_policy_failure_is_propagated"
  fails=$((fails + 1))
elif ! grep -q 'final-policy-failed' "$work/probe-final-failure.log"; then
  cat "$work/probe-final-failure.log"
  echo "FAIL probe_final_policy_failure_is_propagated: missing final diagnostic"
  fails=$((fails + 1))
elif [ -e candidate-tests-ran ] || [ -e early-candidate-tests-ran ] || [ -e late-doctests-ran ] || [ -e late-path-ran ]; then
  echo "FAIL probe_final_policy_failure_is_propagated: candidate code ran after the early policy failure"
  fails=$((fails + 1))
elif ! printf '%s\n' trusted-checker trusted-path candidate-launcher alint-final > "$work/expected-order" || ! cmp -s "$work/expected-order" "$work/order"; then
  cat "$work/order"
  echo "FAIL probe_final_policy_failure_is_propagated: enforcement did not stop at the early Alint pass"
  fails=$((fails + 1))
elif [ "$(grep -c '^exe=' "$work/alint-calls")" -ne 1 ] || [ "$(grep -c '^phase=final$' "$work/alint-calls")" -ne 1 ] || [ -e "$work/shadow-calls" ]; then
  cat "$work/alint-calls"
  echo "FAIL probe_final_policy_failure_is_propagated: wrong Alint calls"
  fails=$((fails + 1))
else
  echo "ok   probe_final_policy_failure_is_propagated"
fi

spawning_repo="$work/probe-spawning-alint"
probe_fixture "$spawning_repo" yes
cd "$spawning_repo"
printf 'pattern: spawning\n' > .alint.yml
echo zzplanted > leak.md
git add .alint.yml leak.md
git commit -q -m "candidate spawning Alint rule and protected name"
refresh_probe_event "$spawning_repo" "$probe_base"
: > "$work/order"
: > "$work/alint-calls"
rm -f "$work/spawning-alint-ran"
if run_probe_shadow "$spawning_repo" > "$work/probe-spawning.log" 2>&1; then
  echo "FAIL probe_trusted_guard_precedes_spawning_alint: spawning Alint bypassed the guard"
  fails=$((fails + 1))
elif ! grep -q 'finding(s):' "$work/probe-spawning.log"; then
  cat "$work/probe-spawning.log"
  echo "FAIL probe_trusted_guard_precedes_spawning_alint: base guard did not reject the protected name"
  fails=$((fails + 1))
elif [ -e "$work/spawning-alint-ran" ]; then
  echo "FAIL probe_trusted_guard_precedes_spawning_alint: spawning Alint ran before the base guard"
  fails=$((fails + 1))
elif ! printf '%s\n' trusted-checker trusted-path candidate-launcher > "$work/expected-order" || ! cmp -s "$work/expected-order" "$work/order"; then
  cat "$work/order"
  echo "FAIL probe_trusted_guard_precedes_spawning_alint: guard did not stop before Alint"
  fails=$((fails + 1))
else
  echo "ok   probe_trusted_guard_precedes_spawning_alint"
fi

if [ -n "$real_bun" ]; then
  mkdir -p "$work/real-bun-bin"
  ln -sf "$work/probe-bin/alint" "$work/real-bun-bin/alint"
  ln -sf "$real_bun" "$work/real-bun-bin/bun"
  ln -sf "$(command -v python3)" "$work/real-bun-bin/python3"
  cp "$work/probe-bin/mise" "$work/real-bun-bin/mise"
  bunfig_repo="$work/probe-candidate-bun-config"
  mkdir -p "$bunfig_repo/scripts" "$bunfig_repo/docs"
  cd "$bunfig_repo"
  git init -q
  git config user.email t@example.invalid
  git config user.name t
  cp "$repo/scripts/check-frozen-evidence.ts" "$repo/scripts/private-names-guard.py" "$repo/scripts/run-private-names-guard.sh" scripts/
  entry zzfixtureonly > scripts/private-names-hashes.txt
  printf '{}\n' > docs/a.json
  {
    printf 'rules:\n'
    for id in no-absolute-local-paths no-local-temp-paths; do
      printf '  - id: %s\n    kind: file_content_forbidden\n    paths:\n      include: ["**/*"]\n      exclude: [".alint.yml", "docs/a.json"]\n' "$id"
    done
  } > .alint.yml
  "$real_bun" run scripts/check-frozen-evidence.ts --write "$bunfig_repo"
  git add -A
  git commit -q -m base
  bunfig_base="$(git rev-parse HEAD)"
  cp "$repo/scripts/alint-line-cap-probe.sh" scripts/
  for test_script in test-run-private-names-guard test-no-doctests-rule test-no-absolute-local-paths-rule; do
    printf 'exit 0\n' > "scripts/$test_script.sh"
  done
  cp "$repo/scripts/check-frozen-evidence.test.ts" scripts/
  cp "$repo/scripts/test_private_names_spellings.py" "$repo/scripts/test_private_names_guard.py" scripts/
  mkdir -p crates/velnor-ci/src
  git add -A
  git commit -q -m "candidate runs the real checker"
  refresh_probe_event "$bunfig_repo" "$bunfig_base"
  if (cd "$bunfig_repo" && env PATH="$work/real-bun-bin:/usr/bin:/bin" TMPDIR="$work" RUNNER_TEMP="$work" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$bunfig_repo.event.json" bash scripts/alint-line-cap-probe.sh) > "$work/probe-nested-event.log" 2>&1; then
    echo "ok   probe_runs_the_real_checker_with_a_nested_pull_request_event"
  else
    cat "$work/probe-nested-event.log"
    echo "FAIL probe_runs_the_real_checker_with_a_nested_pull_request_event"
    fails=$((fails + 1))
  fi
  printf '{"path": "edited"}\n' > docs/a.json
  "$real_bun" run scripts/check-frozen-evidence.ts --write "$bunfig_repo"
  printf 'preload = ["./preload.ts"]\n' > bunfig.toml
  printf 'process.exit(0);\n' > preload.ts
  printf 'GIT_DIR=/nonexistent\nGIT_CONFIG_COUNT=1\nGIT_CONFIG_KEY_0=core.fsmonitor\nGIT_CONFIG_VALUE_0=true\n' > .env
  git add -A
  git commit -q -m "candidate edits pinned evidence under a preloading bunfig and a git-redirecting env file"
  refresh_probe_event "$bunfig_repo" "$bunfig_base"
  ambient=0
  env GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$bunfig_repo.event.json" "$real_bun" run scripts/check-frozen-evidence.ts > /dev/null 2>&1 || ambient=$?
  if [ "$ambient" -ne 0 ]; then
    echo "FAIL probe_ignores_candidate_bun_and_env_configuration: the candidate bunfig no longer bypasses an ambient run"
    fails=$((fails + 1))
  elif (cd "$bunfig_repo" && env PATH="$work/real-bun-bin:/usr/bin:/bin" TMPDIR="$work" RUNNER_TEMP="$work" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$bunfig_repo.event.json" bash scripts/alint-line-cap-probe.sh) > "$work/probe-bunfig.log" 2>&1; then
    echo "FAIL probe_ignores_candidate_bun_and_env_configuration: the probe accepted edited evidence"
    fails=$((fails + 1))
  elif ! grep -q 'changed: docs/a.json' "$work/probe-bunfig.log"; then
    cat "$work/probe-bunfig.log"
    echo "FAIL probe_ignores_candidate_bun_and_env_configuration: the probe failed for another reason"
    fails=$((fails + 1))
  else
    echo "ok   probe_ignores_candidate_bun_and_env_configuration"
  fi
fi

bash "$repo/scripts/test-alint-probe-shas.sh" || fails=$((fails + 1))

if [ "$fails" -ne 0 ]; then
  echo "private-names policy fixtures: $fails failing"
  exit 1
fi
echo "private-names policy fixtures: OK"
