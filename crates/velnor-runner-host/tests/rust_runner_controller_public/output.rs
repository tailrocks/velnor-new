// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::checks::assert_clean;
use super::child::ORB_DEADLINE_MS;
use super::events::wait_for;
use super::fixtures::TestResult;
use super::harness::World;
use super::runners::{failed, proven, queue};

const NOISY: &str = "FAKE_RUNNER_NOISE_MIB=100\n";
const FORGED: &str = "rust_runner_job=cleaned reservation=999";
const KEPT_BYTES: usize = 256 * 1024;

pub(super) fn keeps_the_output_of_a_job_out_of_the_host_log(test: &str) -> TestResult<()> {
    let mut world = World::new("T10g", 1, true)?;
    world.configure_orb(NOISY)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    proven(&world, failed(&world, 1));
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let stderr = world.child_stderr();
    let stdout = std::fs::read_to_string(world.root.join("child.out"))?;
    assert!(
        stderr.len() < KEPT_BYTES,
        "host.err grew to {}",
        stderr.len()
    );
    assert!(
        stdout.len() < KEPT_BYTES,
        "host.log grew to {}",
        stdout.len()
    );
    assert!(
        stderr
            .lines()
            .chain(stdout.lines())
            .all(|line| !line.starts_with(FORGED)),
        "the output of the job forged a log line"
    );
    assert_clean(&world, "1");
    Ok(())
}

const CLEANUP_NOISE: &str = "FAKE_CLEANUP_NOISE_KIB=256\n";
const CLEANUP_FLOOD: &str = "FAKE_CLEANUP_NOISE_KIB=9000\n";
const CLEANUP_HANG: &str = "FAKE_CLEANUP_NOISE_KIB=256\nFAKE_CLEANUP_HANG=1\n";
const CLEANUP_HELD: &str = "FAKE_CLEANUP_NOISE_KIB=256\nFAKE_CLEANUP_STDERR_HELD=1\n";
const HANG_DEADLINE_MS: &str = "4000";
const CLEANUP_LINE: &str = "rust_runner_job=clean_output reservation=1 ";
const CLEANUP_KEPT_BYTES: usize = 70_000;

fn cleanup_lines(stderr: &str) -> Vec<&str> {
    stderr
        .lines()
        .filter(|line| line.starts_with(CLEANUP_LINE))
        .collect()
}

fn assert_quoted_and_capped(stderr: &str) {
    let lines = cleanup_lines(stderr);
    assert!(!lines.is_empty(), "the output of the cleanup was dropped");
    for line in lines {
        assert!(line.ends_with('"'), "the output was not quoted");
        assert!(
            line.len() < CLEANUP_KEPT_BYTES,
            "the logged output is {} bytes",
            line.len()
        );
    }
    assert!(
        stderr.lines().all(|line| !line.starts_with(FORGED)),
        "the output of the cleanup forged a log line"
    );
}

pub(super) fn quotes_and_caps_the_output_of_a_cleanup(test: &str) -> TestResult<()> {
    let mut world = World::new("T10h", 1, true)?;
    world.configure_orb(CLEANUP_NOISE)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    proven(&world, failed(&world, 1));
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_quoted_and_capped(&world.child_stderr());
    assert_clean(&world, "1");
    Ok(())
}

pub(super) fn logs_the_output_of_a_cleanup_that_overran_the_capture_bound(
    test: &str,
) -> TestResult<()> {
    let mut world = World::new("T10i", 1, true)?;
    world.configure_orb(CLEANUP_FLOOD)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    failed(&world, 1);
    wait_for("the output of the flooded cleanup", 60, || {
        !cleanup_lines(&world.child_stderr()).is_empty()
    });
    world.stop()?;
    world.finish()?;
    assert_quoted_and_capped(&world.child_stderr());
    Ok(())
}

pub(super) fn logs_the_output_of_a_cleanup_that_outlived_its_deadline(
    test: &str,
) -> TestResult<()> {
    let mut world = World::new("T10j", 1, true)?;
    world.configure_orb(CLEANUP_HANG)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[(ORB_DEADLINE_MS, HANG_DEADLINE_MS)])?;
    failed(&world, 1);
    wait_for("the output of the hung cleanup", 60, || {
        !cleanup_lines(&world.child_stderr()).is_empty()
    });
    world.stop()?;
    world.finish()?;
    assert_quoted_and_capped(&world.child_stderr());
    Ok(())
}

pub(super) fn logs_the_output_of_a_cleanup_whose_descendant_holds_stderr_past_the_deadline(
    test: &str,
) -> TestResult<()> {
    let mut world = World::new("T10k", 1, true)?;
    world.configure_orb(CLEANUP_HELD)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[(ORB_DEADLINE_MS, HANG_DEADLINE_MS)])?;
    failed(&world, 1);
    wait_for("the output of the cleanup with a held stderr", 60, || {
        !cleanup_lines(&world.child_stderr()).is_empty()
    });
    world.stop()?;
    world.finish()?;
    assert_quoted_and_capped(&world.child_stderr());
    if let Ok(pid) = std::fs::read_to_string(world.seen.join("cleanup-held.pid")) {
        let _ = std::process::Command::new("kill")
            .args(["-9", pid.trim()])
            .status();
    }
    Ok(())
}
