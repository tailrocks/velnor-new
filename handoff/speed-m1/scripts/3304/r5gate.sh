#!/bin/bash
cd /Users/donbeave/Projects/tailrocks/velnor-wt-3076-r3 || exit 99
export MISE_TRUSTED_CONFIG_PATHS=$PWD
NX=(cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_session) | test(shutdown_)')
echo "== green1"; "${NX[@]}" 2>&1 | tail -15; echo rc_green1=${PIPESTATUS[0]}
echo "== clippy"; cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings 2>&1 | tail -15; echo rc_clippy=${PIPESTATUS[0]}
echo "== nofeature"; cargo check --locked -p velnor-runner 2>&1 | tail -5; echo rc_check=${PIPESTATUS[0]}
echo "== mutant"
F=crates/velnor-runner/src/lifecycle/session.rs
sed -i '' '357s|let id = self.auth().id.clone();|let id = String::from("wrong-session");|' $F
git diff --numstat -- $F
git diff -U0 -- $F | grep '^[+-] '
"${NX[@]}" 2>&1 | grep -E "FAIL|Summary" | sort -u | tail -15; echo rc_red=${PIPESTATUS[0]}
git checkout -- $F
git diff --numstat -- $F
echo "== green2"; "${NX[@]}" 2>&1 | tail -4; echo rc_green2=${PIPESTATUS[0]}
