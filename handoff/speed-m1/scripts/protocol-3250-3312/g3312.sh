set -u
cd /Users/donbeave/Projects/tailrocks/velnor-wt-proto-3312-14396
export MISE_TRUSTED_CONFIG_PATHS=$PWD
echo "head=$(git rev-parse HEAD) tree=$(git rev-parse HEAD^{tree}) base=$(git rev-parse feat/issue-3140)"
mise install; echo rc-mise-install=$?
git checkout -- mise.lock; mbx doctor; echo rc-mbx-doctor=$?
cargo --version; rustc --version; cargo nextest --version | head -1
cargo check --locked -p velnor-runner-host; echo rc-check-nofeature=$?
cargo clippy --locked --all-targets -p velnor-runner-host -- -D warnings; echo rc-clippy=$?
cargo nextest run --locked -p velnor-runner-host --no-fail-fast --test-threads 4 -E 'binary(rust_runner_controller_public) | test(source)'; echo rc-green=$?
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/brk3312.ts per-check $PWD; echo rc-break-per-check=$?
git diff --stat | tail -1
cargo nextest run --locked -p velnor-runner-host --no-fail-fast -E 'test(a_message_with_two_unreadable_offers_is_final_after_twelve_deliveries) | test(a_persistently_unreadable_pull_request_answer_is_final_after_twelve_deliveries)'; echo rc-red-per-check=$?
git checkout -- crates; git status --short; echo restored-per-check
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/brk3312.ts single-counter $PWD; echo rc-break-single-counter=$?
git diff --stat | tail -1
cargo nextest run --locked -p velnor-runner-host --no-fail-fast -E 'test(two_persistently_unreadable_messages_each_go_final_after_twelve_deliveries)'; echo rc-red-single-counter=$?
git checkout -- crates; git status --short; echo restored-single-counter
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/brk3312.ts outage-counted $PWD; echo rc-break-outage-counted=$?
git diff --stat | tail -1
cargo nextest run --locked -p velnor-runner-host --no-fail-fast -E 'test(a_persistent_outage_never_makes_a_message_final)'; echo rc-red-outage-counted=$?
git checkout -- crates; git status --short; echo restored-outage-counted
bun /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/b-proto-1536624608/brk3312.ts unbounded $PWD; echo rc-break-unbounded=$?
git diff --stat | tail -1
cargo nextest run --locked -p velnor-runner-host --no-fail-fast -E 'test(a_persistently_unreadable_pull_request_answer_is_final_after_twelve_deliveries) | test(a_message_with_two_unreadable_offers_is_final_after_twelve_deliveries) | test(two_persistently_unreadable_messages_each_go_final_after_twelve_deliveries)'; echo rc-red-unbounded=$?
git checkout -- crates; git status --short; echo restored-unbounded
