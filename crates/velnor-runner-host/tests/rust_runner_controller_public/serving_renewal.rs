// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use super::events::wait_for;
use super::fixtures::TestResult;
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    let mut world = World::new("F6", 1, true)?;
    world.spawn_controller(test, &[])?;
    wait_for("the controller ready", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    let issued = world.fake_state()?["admin_issued"].clone();
    std::fs::write(world.seen.join("expire-admin"), "")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    world.script_refusals(&json!({"poll.expired": {"statuses": [401], "repeat_last": true}}))?;
    wait_for("the heartbeat to leave ready", 90, || {
        world.heartbeat_phase().as_deref() != Some("ready")
    });
    assert_eq!(
        world.fake_state()?["admin_issued"],
        issued,
        "a connection of a repository that turned public obtained a new bearer"
    );
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
