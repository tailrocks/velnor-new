// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;

use super::checks::heartbeat_advances;
use super::child::HOLD_STORE;
use super::events::wait_for;
use super::fixtures::TestResult;
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    let mut world = World::new("T13", 1, true)?;
    world.script_refusals(&json!({"scaleset.get": {"replies": [{"status": 503}]}}))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the held lookup of the scale set", 60, |events| {
        events
            .iter()
            .any(|event| event.label == "scaleset.get" && event.field("status") == "503")
    });
    world.write_host_toml(2)?;
    assert_eq!(
        world.finish()?,
        "Ok(ConfigChanged)",
        "a held startup must notice a changed host.toml before its 30 s retry"
    );
    assert_eq!(world.gh("scaleset.get").len(), 1);
    assert!(world.gh("session.create").is_empty());
    Ok(())
}

pub(super) fn waits_while_the_store_is_held(test: &str) -> TestResult<()> {
    let mut world = World::new("T13b", 1, true)?;
    world.spawn_controller(test, &[(HOLD_STORE, "1")])?;
    wait_for(
        "the startup heartbeat of a controller that waits for the store",
        40,
        || world.heartbeat_phase().as_deref() == Some("startup"),
    );
    heartbeat_advances(&world, 2);
    assert!(
        world.events().is_empty(),
        "a controller started while another one held the host store: {:?}",
        world.events()
    );
    assert!(
        world
            .child_stderr()
            .contains("rust-runner startup held: another controller holds the host store")
    );
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn holds_a_changed_config_until_the_session_is_closed(test: &str) -> TestResult<()> {
    let mut world = World::new("T13c", 1, true)?;
    world.script_refusals(&json!({
        "runner.list": {"statuses": [500], "repeat_last": true},
        "session.delete": {"statuses": [500, 404], "repeat_last": false}
    }))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the session of a held startup", 60, |events| {
        events.iter().any(|event| event.label == "session.create")
    });
    world.write_host_toml(2)?;
    assert_eq!(world.finish()?, "Ok(ConfigChanged)");
    let closes: Vec<String> = world
        .gh("session.delete")
        .iter()
        .map(|event| event.field("status").to_owned())
        .collect();
    assert_eq!(
        closes,
        ["500", "404", "204"],
        "a startup left before a 204 confirmed the close of its session"
    );
    assert!(
        world.child_stderr().contains("session close held"),
        "{}",
        world.child_stderr()
    );
    Ok(())
}

pub(super) fn renews_the_admin_token_while_it_retries_a_close(test: &str) -> TestResult<()> {
    let mut world = World::new("T13e", 1, true)?;
    world.script_refusals(&json!({"runner.list": {"statuses": [500], "repeat_last": true}}))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the session of a held startup", 60, |events| {
        events.iter().any(|event| event.label == "session.create")
    });
    std::fs::write(world.seen.join("expire-admin"), "")?;
    world.write_host_toml(2)?;
    assert_eq!(world.finish()?, "Ok(ConfigChanged)");
    assert!(
        !world.gh("admin.expired").is_empty(),
        "the admin token never expired"
    );
    let closes: Vec<String> = world
        .gh("session.delete")
        .iter()
        .map(|event| event.field("status").to_owned())
        .collect();
    assert_eq!(
        closes,
        ["204"],
        "a close retried with the expired admin token never succeeded"
    );
    Ok(())
}

pub(super) fn counts_a_404_after_a_timed_out_close_as_closed(test: &str) -> TestResult<()> {
    let mut world = World::new("T13d", 1, true)?;
    world.script_refusals(&json!({
        "runner.list": {"statuses": [500], "repeat_last": true},
        "session.stall": {"statuses": [12000], "repeat_last": false},
        "session.delete": {"statuses": [404, 404], "repeat_last": false}
    }))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the session of a held startup", 60, |events| {
        events.iter().any(|event| event.label == "session.create")
    });
    world.write_host_toml(2)?;
    assert_eq!(world.finish()?, "Ok(ConfigChanged)");
    let closes: Vec<String> = world
        .gh("session.delete")
        .iter()
        .map(|event| event.field("status").to_owned())
        .collect();
    assert_eq!(
        closes,
        ["404"],
        "a 404 after a close that timed out must count as closed"
    );
    Ok(())
}

fn held_startup_with_an_open_session(test: &str, tag: &'static str) -> TestResult<World> {
    let mut world = World::new(tag, 1, true)?;
    world.script_refusals(&json!({"runner.list": {"statuses": [500], "repeat_last": true}}))?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the session of a held startup", 60, |events| {
        events.iter().any(|event| event.label == "session.create")
    });
    std::fs::write(world.seen.join("expire-admin"), "")?;
    Ok(world)
}

pub(super) fn close_renews_the_admin_token_after_a_visibility_change(test: &str) -> TestResult<()> {
    let mut world = held_startup_with_an_open_session(test, "T13f")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    world.write_host_toml(2)?;
    wait_for("the close with a renewed bearer", 90, || {
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("status") == "204")
    });
    assert!(!world.gh("admin.expired").is_empty());
    assert_eq!(world.finish()?, "Ok(ConfigChanged)");
    Ok(())
}

pub(super) fn close_refuses_a_repository_with_another_id(test: &str) -> TestResult<()> {
    let mut world = held_startup_with_an_open_session(test, "T13g")?;
    let issued = world.fake_state()?["admin_issued"].clone();
    std::fs::write(world.seen.join("repository-id-changed"), "")?;
    world.write_host_toml(2)?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while std::time::Instant::now() < until {
        assert!(
            world
                .gh("session.delete")
                .iter()
                .all(|event| event.field("status") != "204"),
            "a close succeeded for a repository with another id"
        );
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    assert_eq!(world.fake_state()?["admin_issued"], issued);
    assert!(!world.gh("admin.expired").is_empty());
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
