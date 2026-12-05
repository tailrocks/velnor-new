// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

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
    wait_for("the close of the retired connection", 60, || {
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("status") == "204")
    });
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}
