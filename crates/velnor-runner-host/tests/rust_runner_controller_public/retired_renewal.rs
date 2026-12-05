// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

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
