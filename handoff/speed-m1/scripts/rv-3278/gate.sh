#!/bin/bash
WT=/Users/donbeave/Projects/tailrocks/velnor-wt-rv3278-11585
D=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/rv3278-2849512804
cd $WT || exit 90
export MISE_TRUSTED_CONFIG_PATHS=$PWD
RN="cargo nextest run --locked -p velnor-runner --features test-support --no-fail-fast"
CI="cargo nextest run --locked -p velnor-ci --test it --no-fail-fast"
RSEL='test(/native_checkout_(preflight|redirect)/) | test(/facts::tests::server/)'
CSEL='test(/fetch/)'
echo "== head"; git rev-parse HEAD; git rev-parse HEAD^{tree}
echo "== setup"; mise install; echo rc_mise=$?; git checkout -- mise.lock; mbx doctor; echo rc_doctor=$?
rustc --version; cargo --version; cargo nextest --version | head -1; git --version
echo "== GREEN velnor-ci"; $CI -E "$CSEL" 2>&1 | tail -15; echo rc_green_ci=${PIPESTATUS[0]}
echo "== GREEN velnor-runner"; $RN -E "$RSEL" 2>&1 | tail -20; echo rc_green_rn=${PIPESTATUS[0]}
echo "== PROBE"; cat $D/probe.rs >> crates/velnor-runner/src/broker/facts/tests/server.rs
cargo nextest run --locked -p velnor-runner --features test-support --no-capture -E 'test(probe_variants)' 2>&1 | grep -E "PROBE|error|FAIL|PASS" ; echo rc_probe=${PIPESTATUS[0]}
git checkout -- crates/velnor-runner/src/broker/facts/tests/server.rs; git status --porcelain
echo "== BREAK A (followRedirects removed from GUARDED_GIT_SETTINGS)"
perl -ni -e 'print unless /\("http.followRedirects", "false"\),/' crates/velnor-ci/src/io/fetch.rs; git diff --stat
$CI -E 'test(fetch::token)' 2>&1 | grep -E "PASS|FAIL|left|right|Summary" | head -20; echo rc_breakA=${PIPESTATUS[0]}
git checkout -- crates/velnor-ci/src/io/fetch.rs; git status --porcelain
echo "== RESTORED A"; $CI -E 'test(fetch::token)' 2>&1 | grep -E "PASS|FAIL|Summary"; echo rc_restoredA=${PIPESTATUS[0]}
echo "== BREAK B (scheme/loopback condition -> false)"
perl -pi -e 's/url\.scheme\(\) == "http" && !is_loopback\(&url\)/false/' crates/velnor-runner/src/broker/facts.rs; git diff --stat; git diff -U0 | grep '^[+-]' 
$RN -E "$RSEL" 2>&1 | grep -E "PASS|FAIL|Summary" | head -30; echo rc_breakB=${PIPESTATUS[0]}
git checkout -- crates/velnor-runner/src/broker/facts.rs; git status --porcelain
echo "== BREAK C (runner fetch_env followRedirects value false -> initial)"
perl -pi -e 's/\("GIT_CONFIG_VALUE_1"\.into\(\), "false"\.into\(\)\)/("GIT_CONFIG_VALUE_1".into(), "initial".into())/' crates/velnor-runner/src/broker/git.rs; git diff -U0 | grep '^[+-]'
$RN -E 'test(native_checkout_redirect)' 2>&1 | grep -E "PASS|FAIL|Summary"; echo rc_breakC=${PIPESTATUS[0]}
git checkout -- crates/velnor-runner/src/broker/git.rs; git status --porcelain
echo "== RESTORED B,C"; $RN -E "$RSEL" 2>&1 | grep -E "FAIL|Summary"; echo rc_restoredBC=${PIPESTATUS[0]}
echo "== check no-feature"; cargo check --locked -p velnor-runner; echo rc_check_runner=$?; cargo check --locked -p velnor-ci; echo rc_check_ci=$?
echo "== clippy"; cargo clippy --locked -p velnor-runner --features test-support --all-targets -- -D warnings; echo rc_clippy_runner=$?
cargo clippy --locked -p velnor-ci --all-targets -- -D warnings; echo rc_clippy_ci=$?
echo "== final status"; git status --porcelain; git rev-parse HEAD
echo DONE
