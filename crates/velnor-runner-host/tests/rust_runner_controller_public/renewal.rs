// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use serde_json::json;

use super::child::{RENEWAL_MS, SUPERVISED};
use super::events::wait_for;
use super::fixtures::{TestResult, host_toml_of};
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    let mut world = World::new("R7", 1, true)?;
    let single = std::fs::read_to_string(world.state.join("host.toml"))?;
    let empty = host_toml_of(1, &[])?;
    world.spawn_controller(test, &[(SUPERVISED, "1"), (RENEWAL_MS, "3000")])?;
    world.wait_census("the lone connection serving", &single, &["lab"]);
    std::fs::write(world.seen.join("expire-admin"), "")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    world.write_host_toml_text(&empty)?;
    let until = Instant::now() + Duration::from_secs(60);
    while !world
        .gh("session.delete")
        .iter()
        .any(|event| event.field("status") == "204")
    {
        assert!(
            Instant::now() < until,
            "the retired connection was never closed: {}\n{}",
            world.child_stderr(),
            world
                .events()
                .iter()
                .rev()
                .take(40)
                .map(|event| format!("{} {}", event.label, event.text))
                .collect::<Vec<_>>()
                .join("\n")
        );
        std::thread::sleep(Duration::from_millis(250));
    }
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}

pub(super) fn serving_close(test: &str) -> TestResult<()> {
    let mut world = World::new("R8", 1, true)?;
    world.spawn_controller(test, &[(RENEWAL_MS, "3000")])?;
    wait_for("the controller ready", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    std::fs::write(world.seen.join("expire-admin"), "")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    let failed = world.gh("repo.get").len();
    wait_for("a renewal that the visibility check refuses", 30, || {
        world.gh("repo.get").len() > failed
    });
    world.write_host_toml(2)?;
    assert_eq!(world.finish()?, "Ok(ConfigChanged)");
    assert!(
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("status") == "204"),
        "the session of a restarting controller was left open"
    );
    Ok(())
}

pub(super) fn serving_keeps_the_visibility_check(test: &str) -> TestResult<()> {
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

pub(super) fn startup_404(test: &str) -> TestResult<()> {
    let mut world = World::new("R9", 1, true)?;
    world.script_refusals(&json!({
        "runner.list": {"statuses": [500], "repeat_last": true},
        "session.delete": {"statuses": [404], "repeat_last": true}
    }))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the session", 60, |events| {
        events.iter().any(|event| event.label == "session.create")
    });
    let issued = world.fake_state()?["admin_issued"].clone();
    let visibility_checks = world.gh("repo.get").len();
    world.write_host_toml(2)?;
    world.wait_for_event("three closes answered 404", 90, |events| {
        events
            .iter()
            .filter(|event| event.label == "session.delete")
            .count()
            >= 3
    });
    assert_eq!(
        world.fake_state()?["admin_issued"],
        issued,
        "a 404 close minted a bearer"
    );
    assert_eq!(
        world.gh("repo.get").len(),
        visibility_checks,
        "a 404 close looked the repository up again"
    );
    world.stop()?;
    let _ = world.finish();
    Ok(())
}

pub(super) fn retired_close(test: &str) -> TestResult<()> {
    let mut world = World::new("R10", 1, true)?;
    let empty = host_toml_of(1, &[])?;
    world.spawn_controller(test, &[])?;
    wait_for("the controller ready", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    std::fs::write(world.seen.join("expire-admin"), "")?;
    world.write_host_toml_text(&empty)?;
    wait_for("the close of the retired connection", 15, || {
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("status") == "204")
    });
    world.stop()?;
    let _ = world.finish();
    Ok(())
}

pub(super) fn shutdown_renews_with_identity_mint(test: &str) -> TestResult<()> {
    let mut world = World::new("R11", 1, true)?;
    world.spawn_controller(test, &[])?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    let issued = world.fake_state()?["admin_issued"]
        .as_u64()
        .ok_or("admin issue count")?;
    std::fs::write(world.seen.join("expire-admin"), "")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let after = world.fake_state()?["admin_issued"]
        .as_u64()
        .ok_or("admin issue count")?;
    assert_eq!(
        after,
        issued + 1,
        "shutdown did not mint an identity admin token"
    );
    assert!(
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("status") == "204"),
        "the shutdown close did not reach the session"
    );
    Ok(())
}
