// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{Readiness, controller_readiness};

use super::checks::{acquire_ids, assert_clean, jit_name};
use super::events::wait_for;
use super::fixtures::{TestResult, host_toml_with_runtime};
use super::harness::World;
use super::runners::{failed, held, proven, queue};

const CRASHING_AFTER_START: &str = "FAKE_RUNNER_STARTED=1\nFAKE_RUNNER_EXIT=139\n";
const HELD: &str = "FAKE_RUNNER_HOLD=1\n";

pub(super) fn failures_after_the_job_started_leave_admission_open(test: &str) -> TestResult<()> {
    let mut world = World::new("T10e", 1, true)?;
    world.configure_orb(CRASHING_AFTER_START)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    for number in 1..=3_u64 {
        if number > 1 {
            queue(&world, number)?;
        }
        proven(&world, failed(&world, usize::try_from(number)?));
    }
    world.configure_orb(HELD)?;
    queue(&world, 4)?;
    wait_for("offer 4 to be acquired after three crashes", 60, || {
        acquire_ids(&world) == ["1", "2", "3", "4"]
    });
    let fourth = held(&world, 4);
    assert_ne!(world.heartbeat_phase().as_deref(), Some("runner_failing"));
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    assert!(
        world
            .child_stderr()
            .contains("rust_runner_job=ended reservation=1 exit=failed_after_start("),
        "the failure after the start was not read from the record: {}",
        world.child_stderr()
    );
    world.release(&jit_name(fourth))?;
    proven(&world, fourth);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

pub(super) fn ends_a_job_that_outlives_the_runtime_cap(test: &str) -> TestResult<()> {
    let mut world = World::new("T10f", 1, true)?;
    world.write_host_toml_text(&host_toml_with_runtime(1, 2)?)?;
    world.configure_orb(HELD)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    let job = held(&world, 1);
    proven(&world, job);
    assert!(
        world
            .child_stderr()
            .contains("rust_runner_job=ended reservation=1 exit=timed_out"),
        "the job was not ended at the cap: {}",
        world.child_stderr()
    );
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
