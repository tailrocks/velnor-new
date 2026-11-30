cd /Users/donbeave/Projects/tailrocks/velnor-wt-adm-3037
. /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/adm-w7q3/lib.sh
mise install >$S/mise.log 2>&1; echo "mise install rc=$?"; git checkout -- mise.lock; mbx doctor >$S/doctor.log 2>&1; echo "mbx doctor rc=$?"
RUN='test(/native_checkout_(preflight|redirect)/) | test(/facts::tests::server/)'
echo "== GREEN"
nx green-ci -p velnor-ci -E 'test(/fetch/)'
nx green-runner -p velnor-runner --features test-support -E "$RUN"
echo "== RED 1: drop http.followRedirects"
sed -i '' '/("http.followRedirects", "false"),/d' crates/velnor-ci/src/io/fetch.rs; git diff --stat -- crates/velnor-ci/src/io/fetch.rs | tail -1
nx red1 -p velnor-ci -E 'test(git_under_the_token_never_follows_a_redirect)'
git checkout -- crates/velnor-ci/src/io/fetch.rs
echo "== RED 2: admit non-loopback http"
brk crates/velnor-runner/src/broker/facts.rs 'url.scheme() == "http" && !is_loopback(&url)' 'false'
nx red2 -p velnor-runner --features test-support -E 'test(an_http_server_that_is_not_loopback)'
git checkout -- crates/velnor-runner/src/broker/facts.rs
git status --short
echo "== GATES"
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings >$S/clippy-runner.log 2>&1; echo "clippy runner rc=$?"
cargo clippy --locked -p velnor-ci --all-targets -- -D warnings >$S/clippy-ci.log 2>&1; echo "clippy ci rc=$?"
cargo check --locked -p velnor-runner >$S/check-runner.log 2>&1; echo "check runner rc=$?"
cargo check --locked -p velnor-ci >$S/check-ci.log 2>&1; echo "check ci rc=$?"
