// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;

use crate::checks::assert_clean;
use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::wait_for;
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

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
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL=set -e; umask 077\n",
        hold.display()
    ))?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || {
        reached.exists()
    });
    let observed = world.seen.join("stop-observed");
    world.stop()?;
    wait_for(
        "the controller to observe the stop while the launch is held",
        30,
        || observed.exists(),
    );
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn repro_stop_during_launch_refresh_must_not_start_a_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("R2", 1, true)?;
    world.spawn_controller(
        "launch_stop::repro_stop_during_launch_refresh_must_not_start_a_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    replace_host_runner(&world)?;
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL=set -e; umask 077\n",
        hold.display()
    ))?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || {
        reached.exists()
    });
    let observed = world.seen.join("stop-observed");
    world.stop()?;
    wait_for("the stop to be observed", 30, || observed.exists());
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let events = world.events();
    let started = events.iter().any(crate::events::Event::is_runner_start);
    let stderr = world.child_stderr();
    eprintln!("REPRO_R2 runner_start_after_stop={started}\n{stderr}");
    assert!(!started, "a job started after the stop was requested: {stderr}");
    Ok(())
}

#[test]
fn repro_drain_during_launch_refresh_must_not_start_a_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("R3", 1, true)?;
    world.spawn_controller(
        "launch_stop::repro_drain_during_launch_refresh_must_not_start_a_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    replace_host_runner(&world)?;
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL=set -e; umask 077\n",
        hold.display()
    ))?;
    world.queue_message(75, &[push_offer(1, 7501, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || {
        reached.exists()
    });
    std::fs::write(world.state.join("drain"), "")?;
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    wait_for("the reservation to end", 60, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=ended reservation=1 "))
            || world.child_stderr().contains("refused to launch")
    });
    std::thread::sleep(std::time::Duration::from_secs(3));
    let events = world.events();
    let started = events.iter().any(crate::events::Event::is_runner_start);
    let stderr = world.child_stderr();
    eprintln!("REPRO_R3 runner_start_after_drain={started}\n{stderr}");
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert!(!started, "a job started after the drain marker was written: {stderr}");
    Ok(())
}
