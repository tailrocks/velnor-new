// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::support::{
    Sandbox, breach_record, cleanup, joined, nothing_left, run_dir, started_record,
    stopped_processes, text, wait_until,
};

const ANNOUNCE: &str = "printf 1 >&$VELNOR_SANDBOX_STARTED_FD";

#[test]
fn a_step_that_crashes_the_runner_after_it_started_leaves_a_started_record_and_no_breach() {
    let sandbox = Sandbox::new("sigsegv-pid2");
    let output = sandbox.bash(&format!(
        "{ANNOUNCE}; /bin/bash -c 'kill -SEGV 2'; sleep 30"
    ));
    assert_eq!(output.status.code(), Some(139), "{}", text(&output));
    assert_eq!(started_record(&sandbox), "{\"started\":true}");
    assert_eq!(breach_record(&sandbox), "");
    assert!(nothing_left(&sandbox));
    assert!(cleanup(&sandbox).status.success());
    assert!(!run_dir(&sandbox).exists());
}

#[test]
fn a_runner_that_fails_before_it_announces_the_start_leaves_no_record() {
    let sandbox = Sandbox::new("crash-before-start");
    let output = sandbox.bash("kill -SEGV $$");
    assert_eq!(output.status.code(), Some(139), "{}", text(&output));
    assert_eq!(started_record(&sandbox), "");
    assert!(cleanup(&sandbox).status.success());
}

#[test]
fn a_runner_stopped_by_a_step_hangs_the_parent_until_the_cleanup_kills_the_cgroup() {
    let sandbox = Sandbox::new("sigstop-pid2");
    let script = format!("{ANNOUNCE}; /bin/bash -c 'kill -STOP 2'; sleep 30");
    let mut child = sandbox.spawn(&["/bin/bash", "-c", &script]);
    assert!(joined(&sandbox), "the job never started");
    assert!(
        wait_until(|| stopped_processes(&sandbox) == 1),
        "the runner was not stopped"
    );
    assert!(
        child
            .as_mut()
            .is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_none())),
        "the parent returned although its command is stopped"
    );
    let _ = cleanup(&sandbox);
    assert!(
        wait_until(|| child
            .as_mut()
            .is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_some()))),
        "the parent outlived the cleanup of its cgroup"
    );
    assert!(wait_until(|| cleanup(&sandbox).status.success()));
    assert!(nothing_left(&sandbox));
}
