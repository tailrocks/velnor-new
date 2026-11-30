#!/bin/bash
cd /Users/donbeave/Projects/tailrocks/velnor-wt-3076-r3 || exit 99
export MISE_TRUSTED_CONFIG_PATHS=$PWD
NX=(cargo nextest run --locked --no-fail-fast -p velnor-runner --features test-support -E 'test(lifecycle_session) | test(shutdown_)')
F=crates/velnor-runner/src/lifecycle/session.rs
sed -i '' '357s|let id = self.auth().id.clone();|let id = String::from("wrong-session");|' $F
git diff --numstat -- $F
git diff -U0 -- $F | grep '^[+-] '
"${NX[@]}" 2>&1 | grep -E "^\s+FAIL \[|Summary" | sort -u; echo rc_red=${PIPESTATUS[0]}
git checkout -- $F
git diff --numstat -- $F
"${NX[@]}" 2>&1 | grep -E "Summary"; echo rc_green=${PIPESTATUS[0]}
