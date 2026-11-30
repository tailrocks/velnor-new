#!/bin/bash
SC=/Users/donbeave/Scratch/fix3303-gen-dl
W=/Users/donbeave/Projects/tailrocks/velnor-wt-fix3303-r5n
cd $W || exit 99
export MISE_TRUSTED_CONFIG_PATHS=$PWD
mise install; echo rc_install=$?
git checkout -- mise.lock
mbx doctor; echo rc_doctor=$?
echo "== REGEN (pinned linux velnor-gen 0.1.119)"
rm -rf $SC/clone
git clone -q --no-local $W $SC/clone && git -C $SC/clone remote set-url origin https://github.com/tailrocks/velnor-new; echo rc_clone=$?
docker run --rm -v $SC/clone:/work -v $SC/x:/gen:ro -w /work rust:1.100.0 sh -c 'git config --global --add safe.directory /work && /gen/velnor-gen generate'; echo rc_generate=$?
git -C $SC/clone status --short
git -C $SC/clone diff --stat | tail -3
cp $SC/clone/.velnor/rust-metadata.json $W/.velnor/rust-metadata.json
git status --short
echo "== RED (last-@ cut)"
F=crates/velnor-resource-probe/src/workflow_ref.rs
cp $F $SC/workflow_ref.fixed
cp $SC/broken.rs $F
FILTER='test(~compare_hook_source_matches_unqualified) | test(~first_at_sign) | test(~workflow_ref) | test(~root_workflow_path) | test(~the_ref_is_dropped)'
mise exec -- cargo nextest run --locked -p velnor-resource-probe -p velnor-runner-github -p velnor-runner-host --features test-support,local-mode --no-fail-fast -E "$FILTER"; echo rc_red=$?
cp $SC/workflow_ref.fixed $F
git diff --stat -- $F | tail -1
echo "== GREEN"
mise exec -- cargo nextest run --locked -p velnor-resource-probe -p velnor-runner-github -p velnor-runner-host --features test-support,local-mode -E "$FILTER | test(~hook)"; echo rc_nextest=$?
mise exec -- cargo clippy --locked -p velnor-resource-probe -p velnor-runner-github -p velnor-runner-host --all-targets --features test-support,local-mode -- -D warnings; echo rc_clippy=$?
for c in velnor-resource-probe velnor-runner-github velnor-runner-host; do mise exec -- cargo check --locked -p $c; echo rc_check_$c=$?; done
mise exec -- cargo run --locked -p velnor-gen -- --root . check; echo rc_gen_check=$?
