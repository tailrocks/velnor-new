set -u
cd /Users/donbeave/Projects/tailrocks/velnor-wt-proto-69949
export MISE_TRUSTED_CONFIG_PATHS=$PWD
echo "head=$(git rev-parse HEAD) tree=$(git rev-parse HEAD^{tree}) base=$(git rev-parse origin/main)"
mise install; echo rc-mise-install=$?
git checkout -- mise.lock; mbx doctor; echo rc-mbx-doctor=$?
cargo --version; rustc --version; cargo nextest --version | head -1
cargo check --locked -p velnor-runner; echo rc-check-nofeature=$?
cargo clippy --locked --all-targets -p velnor-runner --features test-support -- -D warnings; echo rc-clippy=$?
cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_renew) | test(protocol_acquire_renew)'; echo rc-green=$?
cargo nextest run --locked -p velnor-runner --features test-support --stress-count 10 -E 'test(lifecycle_runs_the_job_once_a_renewal_follows_an_invalid_deadline) | test(lifecycle_does_not_run_the_job_while_every_renewal_answers_an_invalid_deadline)'; echo rc-stress=$?
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/break3250.ts crates/velnor-runner/src/protocol/run_service/renew.rs; echo rc-break=$?
git diff --stat
cargo nextest run --locked -p velnor-runner --features test-support --no-fail-fast -E 'test(lifecycle_runs_the_job_once_a_renewal_follows_an_invalid_deadline) | test(lifecycle_does_not_run_the_job_while_every_renewal_answers_an_invalid_deadline)'; echo rc-red=$?
git checkout -- crates; git status --short; echo restored
cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_runs_the_job_once_a_renewal_follows_an_invalid_deadline) | test(lifecycle_does_not_run_the_job_while_every_renewal_answers_an_invalid_deadline)'; echo rc-green-after-restore=$?
cargo run --locked --package velnor-gen --bin velnor-gen -- --root . check --verify-release; echo rc-velnor-gen=$?
