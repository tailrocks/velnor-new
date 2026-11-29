// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::support::{Sandbox, cleanup, nothing_left, run_dir, text};

const ANNOUNCE: &str = "printf 1 >&$VELNOR_SANDBOX_STARTED_FD";
const MEBIBYTE: usize = 1 << 20;

#[test]
fn a_job_that_writes_100_mib_to_its_descriptors_reaches_nobody_outside() {
    let sandbox = Sandbox::new("output-flood").keeping_the_output_private();
    let output = sandbox.bash(&format!(
        "{ANNOUNCE}; head -c {size} /dev/zero; head -c {size} /dev/zero >&2; echo flooded",
        size = 100 * MEBIBYTE
    ));
    assert!(output.status.success(), "{}", text(&output));
    let seen = output.stdout.len() + output.stderr.len();
    assert!(
        seen < 4096,
        "the parent passed {seen} bytes of job output on"
    );
    assert!(nothing_left(&sandbox));
    assert!(cleanup(&sandbox).status.success());
    assert!(!run_dir(&sandbox).exists());
}

#[test]
fn a_step_cannot_open_the_output_of_the_runner_again_through_proc() {
    let sandbox = Sandbox::new("output-reopen").keeping_the_output_private();
    let output = sandbox.bash("head -c 10 /dev/zero > /proc/2/fd/1; echo status=$? >&2; exit 3");
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    assert!(
        text(&output).contains("Permission denied"),
        "{}",
        text(&output)
    );
    assert!(cleanup(&sandbox).status.success());
}

#[test]
fn the_output_of_a_runner_that_failed_before_the_job_started_is_passed_on_once() {
    let sandbox = Sandbox::new("output-before-start").keeping_the_output_private();
    let output = sandbox.bash("echo error: the JIT is unreadable >&2; exit 3");
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    assert!(
        text(&output).contains("the JIT is unreadable"),
        "{}",
        text(&output)
    );
    assert!(cleanup(&sandbox).status.success());
}

#[test]
fn the_output_of_a_job_that_started_is_never_passed_on() {
    let sandbox = Sandbox::new("output-after-start").keeping_the_output_private();
    let output = sandbox.bash(&format!("{ANNOUNCE}; echo hostile line; exit 3"));
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    assert!(!text(&output).contains("hostile line"), "{}", text(&output));
    assert!(cleanup(&sandbox).status.success());
}
