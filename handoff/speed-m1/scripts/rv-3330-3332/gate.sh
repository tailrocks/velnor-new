#!/bin/bash
W="$1"; FILTER="$2"; PFX="$3"; shift 3
P=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/rvw-83203
cd "$W" || exit 1
export MISE_TRUSTED_CONFIG_PATHS="$PWD"
nx() { cargo nextest run --locked -p velnor-runner --features test-support -E "$FILTER" --no-fail-fast "$@"; }
echo "== env"; git rev-parse HEAD; git rev-parse 'HEAD^{tree}'; date -u
mise install; echo rc_mise=$?
git checkout -- mise.lock
mbx doctor; echo rc_doctor=$?
cargo --version; cargo nextest --version | head -1; mbx --version
echo "== GREEN"; nx 2>&1 | tail -15; echo rc_green=${PIPESTATUS[0]}
echo "== GREEN stress"; nx --stress-count 10 2>&1 | tail -6; echo rc_stress=${PIPESTATUS[0]}
for b in "$@"; do
  echo "== BREAK $b"; git apply "$P/$b-$PFX.patch"; echo rc_apply=$?; git diff --stat | tail -1
  nx 2>&1 | grep -E 'FAIL|Summary|error(\[|:)' | sort -u | head -20; echo rc_$b=${PIPESTATUS[0]}
  git checkout -- crates; git status --short
done
echo "== GREEN after restore"; nx 2>&1 | tail -4; echo rc_green2=${PIPESTATUS[0]}
echo "== CHECK nofeature"; cargo check --locked -p velnor-runner 2>&1 | tail -3; echo rc_check=${PIPESTATUS[0]}
echo "== CLIPPY"; cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings 2>&1 | tail -5; echo rc_clippy=${PIPESTATUS[0]}
echo "== DONE"
