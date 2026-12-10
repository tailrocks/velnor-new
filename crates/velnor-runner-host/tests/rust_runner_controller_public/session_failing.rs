// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use velnor_runner_host::{Readiness, controller_readiness};

use super::child::SUPERVISED;
use super::events::wait_for;
use super::fixtures::{KEYCHAIN_REFERENCE, Spec, TestResult, host_toml_of};
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    let (lab, second) = (Spec::lab(KEYCHAIN_REFERENCE), Spec::second());
    let mut world = World::with_extra("F5", 2, false, &[second])?;
    let both = host_toml_of(2, &[lab, second])?;
    let only_second = host_toml_of(2, &[second])?;
    world.write_host_toml_text(&both)?;
    world.spawn_controller(test, &[(SUPERVISED, "1")])?;
    world.wait_census("both connections serving", &both, &["lab", "second"]);

    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-expired"},
        "session.refresh": {"statuses": [500], "repeat_last": true, "until": "seen/release-expired"}
    }))?;
    wait_for("the session_failing heartbeat", 90, || {
        world.heartbeat_phase().as_deref() == Some("session_failing")
    });

    world.write_host_toml_text(&only_second)?;
    world.wait_census("the census without lab", &only_second, &["second"]);
    std::fs::write(world.seen.join("release-expired"), "")?;
    wait_for(
        "the ready heartbeat of the remaining connection",
        60,
        || world.heartbeat_phase().as_deref() == Some("ready"),
    );
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Stopped)");
    Ok(())
}
