#!/bin/bash
cd /Users/donbeave/Projects/tailrocks/velnor-wt-rv3265b-30801
export MISE_TRUSTED_CONFIG_PATHS=$PWD
F=crates/velnor-ci/src/io/audit/dep_info.rs
cp nextest-slow.toml /dev/null 2>&1
echo "== narrow green"
cargo nextest run --locked -p velnor-ci -E 'test(~outside_reads) | test(~dep_info) | test(output_directory_of_another_package)' --no-fail-fast; echo rc_green=$?
echo "== red: disable check"
sed -i.orig 's/\.any(|out| Some(out) != own \&\& full\.starts_with(out))/.any(|out| false \&\& Some(out) != own \&\& full.starts_with(out))/' $F
git diff --stat
cargo nextest run --locked -p velnor-ci -E 'test(through_an_in_repository_path) | test(through_a_repository_symlink)' --no-fail-fast; echo rc_red=$?
rm -f $F.orig; git checkout -- $F; git status --short
echo "== red2: lexical resolved"
sed -i.orig 's/resolve(path).map_err(|error| unresolved(path, &error))/Ok(normalize(path))/' $F
git diff --stat
cargo nextest run --locked -p velnor-ci -E 'test(through_a_repository_symlink) | test(symlinked_own_output)' --no-fail-fast; echo rc_red2=$?
rm -f $F.orig; git checkout -- $F; git status --short
echo "== check"
cargo check --locked -p velnor-ci; echo rc_check=$?
echo "== clippy"
cargo clippy --locked -p velnor-ci --all-targets -- -D warnings; echo rc_clippy=$?
