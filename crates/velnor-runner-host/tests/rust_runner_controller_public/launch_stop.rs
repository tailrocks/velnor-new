// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use crate::checks::assert_clean;
use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::wait_for;
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

const SLOW_GUEST: &str = "FAKE_ORB_SLOW_GUEST_MS=800\n";
const STOP_SEEN_WITHIN: Duration = Duration::from_millis(1500);

fn replace_host_runner(world: &World) -> TestResult<()> {
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, "a different runner build")?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    Ok(())
}

#[test]
fn a_stop_during_a_launch_refresh_is_seen_by_the_controller_at_once() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T74", 1, true)?;
    world.spawn_controller(
        "launch_stop::a_stop_during_a_launch_refresh_is_seen_by_the_controller_at_once",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    replace_host_runner(&world)?;
    world.configure_orb(SLOW_GUEST)?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || {
        world
            .events()
            .iter()
            .filter(|event| event.is_orb("umask 077"))
            .count()
            == 2
    });
    let observed = world.seen.join("stop-observed");
    let asked = Instant::now();
    world.stop()?;
    wait_for("the controller to observe the stop", 30, || {
        observed.exists()
    });
    let seen_after = asked.elapsed();
    world.configure_orb("")?;
    assert!(
        seen_after < STOP_SEEN_WITHIN,
        "the controller loop was blocked by the launch for {seen_after:?}: {}",
        world.child_stderr()
    );
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
