// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use super::child::{RENEWAL_MS, SUPERVISED};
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
