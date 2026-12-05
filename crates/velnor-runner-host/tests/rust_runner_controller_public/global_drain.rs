// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde_json::json;
use velnor_runner_host::wait_for_rust_runner_drain;

use super::events::wait_for;
use super::fixtures::{TestResult, host_toml_of};
use super::harness::World;
use super::world_files::TOKEN_A;

const WEDGED: &str = "FAKE_RUNNER_HOLD=1\nFAKE_CLEANUP_WEDGE=1\n";

fn started(test: &str, tag: &'static str, wedged: bool) -> TestResult<World> {
    let mut world = World::new(tag, 1, true)?;
    world.write_host_toml_text(&host_toml_of(1, &[])?)?;
    if wedged {
        std::fs::create_dir_all(world.work().join("99/data"))?;
        world.configure_orb(WEDGED)?;
    }
    world.write_marker("drain", TOKEN_A)?;
    world.spawn_controller(test, &[])?;
    Ok(world)
}

fn reconciled_with(world: &World, occupied: u64) {
    wait_for(
        "a reconciled census of a host without connections",
        60,
        || {
            world.census().is_some_and(|census| {
                census["progress"] == "reconciled"
                    && census["occupied"] == occupied
                    && census["connections"] == json!([])
            })
        },
    );
}

pub(super) fn wedged(test: &str) -> TestResult<()> {
    let mut world = started(test, "G1", true)?;
    reconciled_with(&world, 1);
    assert!(!wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(2)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn clean(test: &str) -> TestResult<()> {
    let mut world = started(test, "G2", false)?;
    reconciled_with(&world, 0);
    assert!(wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(20)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
