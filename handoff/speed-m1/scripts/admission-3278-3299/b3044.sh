cd /Users/donbeave/Projects/tailrocks/velnor-wt-adm-3044
. /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/adm-w7q3/lib.sh
mise install >$S/mise44.log 2>&1; echo "mise install rc=$?"; git checkout -- mise.lock; mbx doctor >$S/doctor44.log 2>&1; echo "mbx doctor rc=$?"
F=(-p velnor-runner --features test-support)
echo "== GREEN"
nx g44 "${F[@]}" -E 'test(/exec_cancel/) | test(/lifecycle_cancel/)'
nx g44-stress "${F[@]}" --stress-count 10 -E 'test(/exec_cancel/) | test(a_hosted_runner_shutdown_message) | test(a_job_cancellation_message_still)'
echo "== RED a: a shutdown no longer skips enabled steps"
sed -i '' 's/step.enabled \&\& !shut_down/step.enabled/' crates/velnor-runner/src/exec/job.rs; git diff --stat -- crates/velnor-runner/src/exec/job.rs | tail -1
nx r44a "${F[@]}" -E 'test(a_shutdown_stops_a_step_that_survives)'
git checkout -- crates/velnor-runner/src/exec/job.rs
echo "== RED b: the shut_down arm of stop_unless_surviving is a no-op"
sed -i '' 's/() = job.shut_down() => halt.cancel(),/() = job.shut_down() => {}/' crates/velnor-runner/src/exec/timeout.rs; git diff --stat -- crates/velnor-runner/src/exec/timeout.rs | tail -1
nx r44b "${F[@]}" -E 'test(a_shutdown_stops_a_step_that_survives)'
git checkout -- crates/velnor-runner/src/exec/timeout.rs
echo "== RED c: interrupted_status returns Cancelled on shutdown"
sed -i '' '/fn interrupted_status/,/^    }/ s/JobStatus::Failure/JobStatus::Cancelled/' crates/velnor-runner/src/exec/job.rs; git diff --stat -- crates/velnor-runner/src/exec/job.rs | tail -1
nx r44c "${F[@]}" -E 'test(a_shutdown_stops_a_step_that_survives)'
git checkout -- crates/velnor-runner/src/exec/job.rs
git status --short
echo "== GATES"
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings >$S/clippy44.log 2>&1; echo "clippy runner rc=$?"
cargo check --locked -p velnor-runner >$S/check44.log 2>&1; echo "check runner rc=$?"
