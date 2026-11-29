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
