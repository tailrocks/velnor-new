// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde_json::json;
use velnor_runner_host::{ConnectionId, wait_for_rust_runner_connection_drain};

use super::child::SUPERVISED;
use super::events::wait_for;
use super::fixtures::{KEYCHAIN_REFERENCE, Spec, TestResult, host_toml_of};
use super::harness::World;
use super::world_files::TOKEN_A;

fn drained(world: &World, id: &str, wait: Duration) -> TestResult<bool> {
    Ok(wait_for_rust_runner_connection_drain(
        &world.state,
        &ConnectionId::parse(id)?,
        wait,
    )?)
}

pub(super) fn run(test: &str) -> TestResult<()> {
    let (lab, second) = (Spec::lab(KEYCHAIN_REFERENCE), Spec::second());
    let mut world = World::with_extra("S3", 2, false, &[second])?;
    let both = host_toml_of(2, &[lab, second])?;
    world.write_host_toml_text(&both)?;
    world.write_marker("connection-drain/lab", TOKEN_A)?;
    world.write_marker("connection-drain/second", TOKEN_A)?;
    world.script_refusals(&json!({
        "runner.list": {"statuses": [500], "repeat_last": true, "until": "seen/release-clear"}
    }))?;
    world.spawn_controller(test, &[(SUPERVISED, "1")])?;

    world.wait_for_event("the failed clear of lab", 90, |events| {
        events
            .iter()
            .any(|event| event.label == "runner.list" && event.field("status") == "500")
    });
    wait_for("a swept census that lists no connection", 60, || {
        world.census().is_some_and(|census| {
            census["progress"] == "swept" && census["connections"] == json!([])
        })
    });
    let short = Duration::from_secs(3);
    assert!(
        !drained(&world, "lab", short)?,
        "lab drained before its clear"
    );
    assert!(
        !drained(&world, "second", short)?,
        "second drained before startup reached it"
    );

    std::fs::write(world.seen.join("release-clear"), "")?;
    assert!(drained(&world, "lab", Duration::from_secs(90))?);
    assert!(
        world
            .gh("runner.list")
            .iter()
            .any(|event| event.field("status") == "200"),
        "lab drained without a clear that listed its runners"
    );
    assert!(drained(&world, "second", Duration::from_secs(90))?);

    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}

pub(super) fn transient_set_failure(test: &str) -> TestResult<()> {
    let mut world = World::new("S4", 1, false)?;
    world.script_refusals(&json!({
        "scaleset.create": {"statuses": [500], "repeat_last": true}
    }))?;
    world.write_marker("connection-drain/lab", TOKEN_A)?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the failed create of the scale set", 90, |events| {
        events
            .iter()
            .any(|event| event.label == "scaleset.create" && event.field("status") == "500")
    });
    wait_for("a swept census that lists no connection", 60, || {
        world.census().is_some_and(|census| {
            census["progress"] == "swept" && census["connections"] == json!([])
        })
    });
    assert!(
        !drained(&world, "lab", Duration::from_secs(3))?,
        "a transient failure of the set step listed the connection"
    );
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
