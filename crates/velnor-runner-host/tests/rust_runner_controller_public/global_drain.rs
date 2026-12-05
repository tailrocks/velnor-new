// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use velnor_runner_host::wait_for_rust_runner_drain;

use super::child::SUPERVISED;
use super::events::wait_for;
use super::fixtures::{TestResult, host_toml_of};
use super::harness::World;
use super::world_files::TOKEN_A;

const WEDGED: &str = "FAKE_RUNNER_HOLD=1\nFAKE_CLEANUP_WEDGE=1\n";

fn without_connections(test: &str, tag: &'static str, wedged: bool) -> TestResult<World> {
    let mut world = World::new(tag, 1, true)?;
    if wedged {
        std::fs::create_dir_all(world.work().join("99/data"))?;
        world.configure_orb(WEDGED)?;
    }
    world.write_marker("drain", TOKEN_A)?;
    world.spawn_controller(test, &[(SUPERVISED, "1")])?;
    wait_for("the controller reconciled with its connection", 60, || {
        world
            .census()
            .is_some_and(|census| census["progress"] == "reconciled")
    });
    let none = host_toml_of(1, &[])?;
    world.write_host_toml_text(&none)?;
    world.wait_census("the config without connections", &none, &[]);
    Ok(world)
}

fn occupied(world: &World) -> u64 {
    world
        .census()
        .and_then(|census| census["occupied"].as_u64())
        .unwrap_or(u64::MAX)
}

pub(super) fn wedged(test: &str) -> TestResult<()> {
    let mut world = without_connections(test, "G1", true)?;
    assert_eq!(occupied(&world), 1);
    assert!(!wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(2)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}

pub(super) fn clean(test: &str) -> TestResult<()> {
    let mut world = without_connections(test, "G2", false)?;
    assert_eq!(occupied(&world), 0);
    assert!(wait_for_rust_runner_drain(
        &world.state,
        Duration::from_secs(20)
    )?);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}
