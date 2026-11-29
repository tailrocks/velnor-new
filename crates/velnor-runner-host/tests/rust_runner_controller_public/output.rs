// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::checks::assert_clean;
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
const CLEANUP_LINE: &str = "rust_runner_job=clean_output reservation=1 ";
const CLEANUP_KEPT_BYTES: usize = 70_000;

pub(super) fn quotes_and_caps_the_output_of_a_cleanup(test: &str) -> TestResult<()> {
    let mut world = World::new("T10h", 1, true)?;
    world.configure_orb(CLEANUP_NOISE)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    proven(&world, failed(&world, 1));
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let stderr = world.child_stderr();
    let logged: Vec<&str> = stderr
        .lines()
        .filter(|line| line.starts_with(CLEANUP_LINE))
        .collect();
    assert!(!logged.is_empty(), "the output of the cleanup was dropped");
    for line in logged {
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
    assert_clean(&world, "1");
    Ok(())
}
