cd /Users/donbeave/Projects/tailrocks/velnor-wt-adm-3039
. /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/adm-w7q3/lib.sh
mise install >$S/mise39.log 2>&1; echo "mise install rc=$?"; git checkout -- mise.lock; mbx doctor >$S/doctor39.log 2>&1; echo "mbx doctor rc=$?"
F=(-p velnor-runner --features test-support)
echo "== GREEN"
nx g39 "${F[@]}" -E 'test(/native_artifact_header_wait/)'
nx g39-stress "${F[@]}" --stress-count 10 -E 'test(a_slow_response_header_is_not_cut) | test(a_response_header_that_never_arrives)'
echo "== RED 1: no header wait on the blob GET"
sed -i '' '/^            header_wait(),$/ s/header_wait()/Duration::MAX/' crates/velnor-runner/src/native/artifact/transfer.rs; git diff --stat -- crates/velnor-runner/src/native/artifact/transfer.rs | tail -1
nx r39a "${F[@]}" -E 'test(a_response_header_that_never_arrives)'
git checkout -- crates/velnor-runner/src/native/artifact/transfer.rs
echo "== RED 2: the call timeout cuts the header wait"
sed -i '' '/^            header_wait(),$/ s/header_wait()/call_timeout()/' crates/velnor-runner/src/native/artifact/transfer.rs; git diff --stat -- crates/velnor-runner/src/native/artifact/transfer.rs | tail -1
nx r39b "${F[@]}" -E 'test(a_slow_response_header_is_not_cut)'
git checkout -- crates/velnor-runner/src/native/artifact/transfer.rs
git status --short
echo "== GATES"
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings >$S/clippy39.log 2>&1; echo "clippy runner rc=$?"
cargo check --locked -p velnor-runner >$S/check39.log 2>&1; echo "check runner rc=$?"
