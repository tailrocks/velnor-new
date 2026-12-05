// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::checks::jit_name;
use super::child::{RENEWAL_MS, SUPERVISED};
use super::events::wait_for;
use super::fixtures::{KEYCHAIN_REFERENCE, Spec, TestResult, WORKFLOW, host_toml_of, push_offer};
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    let (lab, second) = (Spec::lab(KEYCHAIN_REFERENCE), Spec::second());
    let mut world = World::with_extra("R7", 3, false, &[second])?;
    let both = host_toml_of(3, &[lab, second])?;
    let only_second = host_toml_of(3, &[second])?;
    world.write_host_toml_text(&both)?;
    world.configure_orb("FAKE_RUNNER_HOLD=1\n")?;
    world.queue_message(21, &[push_offer(1, 2101, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[(SUPERVISED, "1"), (RENEWAL_MS, "3000")])?;
    let first = world.held_job(1);
    let issued = world.fake_state()?["admin_issued"].clone();
    std::fs::write(world.seen.join("expire-admin"), "")?;
    std::fs::write(world.seen.join("repository-turned-public"), "")?;
    world.write_host_toml_text(&only_second)?;
    wait_for("a new bearer for the retired connection", 60, || {
        world
            .fake_state()
            .is_ok_and(|state| state["admin_issued"] != issued)
    });
    world.release(&jit_name(first))?;
    wait_for("the close of the retired connection", 60, || {
        world
            .gh("session.delete")
            .iter()
            .any(|event| event.field("set") == "7" && event.field("status") == "204")
    });
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}
