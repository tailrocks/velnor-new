// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use velnor_runner_host::wait_for_rust_runner_drain;

use super::events::wait_for;
use super::fixtures::TestResult;
use super::harness::World;
use super::world_files::TOKEN_A;

const WEDGED: &str = "FAKE_RUNNER_HOLD=1\nFAKE_CLEANUP_WEDGE=1\n";

fn reconciled_host(
    test: &str,
    tag: &'static str,
    wedged: bool,
    occupied: u64,
) -> TestResult<World> {
    let mut world = World::new(tag, 1, true)?;
    if wedged {
        std::fs::create_dir_all(world.work().join("99/data"))?;
        world.configure_orb(WEDGED)?;
    }
    world.write_marker("drain", TOKEN_A)?;
    world.spawn_controller(test, &[])?;
    wait_for(
        "a reconciled census with the held slots counted",
        60,
        || {
            world.census().is_some_and(|census| {
                census["progress"] == "reconciled" && census["occupied"] == occupied
            })
        },
    );
    Ok(world)
}

pub(super) fn wedged(test: &str) -> TestResult<()> {
    let mut world = reconciled_host(test, "G1", true, 1)?;
    assert!(!wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(2)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn clean(test: &str) -> TestResult<()> {
    let mut world = reconciled_host(test, "G2", false, 0)?;
    assert!(wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(20)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
