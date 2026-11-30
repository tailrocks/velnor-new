set -u
cd /Users/donbeave/Projects/tailrocks/velnor-wt-proto-3296-3855
export MISE_TRUSTED_CONFIG_PATHS=$PWD
echo "head=$(git rev-parse HEAD) tree=$(git rev-parse HEAD^{tree}) base=$(git rev-parse feat/issue-3079)"
mise install; echo rc-mise-install=$?
git checkout -- mise.lock; mbx doctor; echo rc-mbx-doctor=$?
cargo --version; rustc --version; cargo nextest --version | head -1
cargo check --locked -p velnor-runner-host; echo rc-check-nofeature=$?
cargo clippy --locked --all-targets -p velnor-runner-host -- -D warnings; echo rc-clippy=$?
cargo nextest run --locked -p velnor-runner-host -E 'test(session_401)'; echo rc-green=$?
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/break3296.ts crates/velnor-runner-host/src/rust_runner/controller/sessions.rs; echo rc-break=$?
git diff --stat
cargo nextest run --locked -p velnor-runner-host --no-fail-fast -E 'test(a_401_received_while_stopping_does_not_refresh_the_session) | test(a_401_on_acknowledge_while_stopping_does_not_refresh_the_session) | test(a_401_poll_while_stopping_does_not_refresh_the_session)'; echo rc-red=$?
git checkout -- crates; git status --short; echo restored
cargo nextest run --locked -p velnor-runner-host -E 'test(a_401_received_while_stopping_does_not_refresh_the_session) | test(a_401_on_acknowledge_while_stopping_does_not_refresh_the_session) | test(a_401_poll_while_stopping_does_not_refresh_the_session)'; echo rc-green-after-restore=$?
