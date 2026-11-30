set -u
cd /Users/donbeave/Projects/tailrocks/velnor-wt-proto-3267-400
export MISE_TRUSTED_CONFIG_PATHS=$PWD
echo "head=$(git rev-parse HEAD) tree=$(git rev-parse HEAD^{tree}) base=$(git rev-parse feat/issue-3078)"
mise install; echo rc-mise-install=$?
git checkout -- mise.lock; mbx doctor; echo rc-mbx-doctor=$?
cargo --version; rustc --version; cargo nextest --version | head -1
cargo check --locked -p velnor-runner; echo rc-check-nofeature=$?
cargo clippy --locked --all-targets -p velnor-runner --features test-support -- -D warnings; echo rc-clippy=$?
cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_report) | test(lifecycle_logs) | test(lifecycle_dropped_logs)'; echo rc-green=$?
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/break3267.ts crates/velnor-runner/src/lifecycle/report.rs; echo rc-break=$?
git diff --stat
cargo nextest run --locked -p velnor-runner --features test-support --no-fail-fast -E 'test(lifecycle_dropped_logs)'; echo rc-red=$?
git checkout -- crates; git status --short; echo restored
cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_dropped_logs)'; echo rc-green-after-restore=$?
