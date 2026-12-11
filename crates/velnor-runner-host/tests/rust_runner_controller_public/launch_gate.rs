// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use crate::checks::assert_clean;
use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::wait_for;
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

const NO_PROBE_MS: &str = "3600000";
const BEYOND_THE_STOP_WINDOW: Duration = Duration::from_secs(36);

struct Held {
    world: World,
    hold: PathBuf,
}

impl Held {
    fn release(&self) -> TestResult<()> {
        std::fs::remove_file(&self.hold)?;
        self.world.configure_orb("")
    }

    fn installed_stats(&self) -> usize {
        self.world
            .events()
            .iter()
            .filter(|event| {
                event.is_orb("stat -c %n %u %g %a %F /var/lib/velnor/bin/velnor-runner")
            })
            .count()
    }

    fn sandboxes(&self) -> usize {
        self.world
            .events()
            .iter()
            .filter(|event| event.is_orb("sandbox --profile job"))
            .count()
    }
}

fn held_refresh(tag: &'static str, test: &str, message: u64) -> TestResult<Held> {
    held_refresh_of(tag, 1, test, message)
}

fn held_refresh_of(tag: &'static str, capacity: u32, test: &str, message: u64) -> TestResult<Held> {
    let mut world = World::new(tag, capacity, true)?;
    world.spawn_controller(test, &[(MACHINE_PROBE_MS, NO_PROBE_MS)])?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, "a different runner build")?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL=set -e; umask 077\n",
        hold.display()
    ))?;
    world.queue_message(message, &[push_offer(1, 7000 + message, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || {
        reached.exists()
    });
    Ok(Held { world, hold })
}

#[test]
fn a_drain_requested_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox() -> TestResult<()>
{
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut held = held_refresh(
        "T76",
        "launch_gate::a_drain_requested_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox",
        76,
    )?;
    std::fs::write(held.world.state.join("drain"), "")?;
    held.release()?;
    wait_for("the refused launch to be cleaned", 60, || {
        held.world
            .child_stderr()
            .contains("rust_runner_job=cleaned reservation=1")
    });
    assert_eq!(held.sandboxes(), 0, "a sandbox started after the drain");
    assert!(
        !held.world.seen.join("1.jit").exists(),
        "the JIT reached the guest after the drain"
    );
    held.world.stop()?;
    assert_eq!(held.world.finish()?, "Ok(Shutdown)");
    assert_clean(&held.world, "1");
    Ok(())
}

#[test]
fn a_stop_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut held = held_refresh(
        "T77",
        "launch_gate::a_stop_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox",
        77,
    )?;
    held.world.stop()?;
    held.release()?;
    assert_eq!(held.world.finish()?, "Ok(Shutdown)");
    assert_eq!(held.sandboxes(), 0, "a sandbox started after the stop");
    assert!(!held.world.seen.join("1.jit").exists());
    assert!(
        held.world
            .child_stderr()
            .contains("rust_runner_job=cleaned reservation=1")
    );
    assert_clean(&held.world, "1");
    Ok(())
}

#[test]
fn a_launch_that_outlives_the_stop_window_is_cleaned_only_after_it_returns() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut held = held_refresh(
        "T75",
        "launch_gate::a_launch_that_outlives_the_stop_window_is_cleaned_only_after_it_returns",
        75,
    )?;
    held.world.stop()?;
    std::thread::sleep(BEYOND_THE_STOP_WINDOW);
    let stderr = held.world.child_stderr();
    assert!(
        !stderr.contains("cleaned reservation=1") && !stderr.contains("unsettled"),
        "the controller proved a reservation whose launch had not returned: {stderr}"
    );
    assert!(
        !std::fs::read_to_string(held.world.root.join("child.out"))
            .unwrap_or_default()
            .contains("CONTROLLER_EXIT"),
        "the controller exited with a launch in flight"
    );
    held.release()?;
    assert_eq!(held.world.finish()?, "Ok(Shutdown)");
    assert_eq!(
        held.sandboxes(),
        0,
        "a sandbox started after the stop window"
    );
    assert!(!held.world.seen.join("1.jit").exists());
    assert_clean(&held.world, "1");
    Ok(())
}

#[test]
fn a_launch_queued_on_the_refresh_lock_does_not_refresh_after_a_stop() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut held = held_refresh_of(
        "T78",
        2,
        "launch_gate::a_launch_queued_on_the_refresh_lock_does_not_refresh_after_a_stop",
        78,
    )?;
    held.world
        .queue_message(79, &[push_offer(2, 7902, "main", WORKFLOW)])?;
    held.world
        .wait_for_event("the jit of the second job", 60, |events| {
            events.iter().filter(|event| event.label == "jit").count() == 2
        });
    wait_for("the controller census to show admission open", 30, || {
        held.world
            .census_tally("lab")
            .is_some_and(|tally| tally["admitting"] == true)
    });
    held.world.stop()?;
    wait_for("the controller census to close admission", 30, || {
        held.world
            .census_tally("lab")
            .is_some_and(|tally| tally["admitting"] == false)
    });
    let before = held.installed_stats();
    held.release()?;
    assert_eq!(held.world.finish()?, "Ok(Shutdown)");
    assert_eq!(
        held.installed_stats() - before,
        1,
        "the queued launch refreshed after the stop"
    );
    assert_eq!(held.sandboxes(), 0);
    Ok(())
}

const INSTALLED_SUM: &str = "sha256sum /var/lib/velnor/bin/velnor-runner";

fn hold_call(world: &World, hold: &std::path::Path, call: &str) -> TestResult<()> {
    std::fs::write(hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL={call}\n",
        hold.display()
    ))
}

fn closed_between_the_gate_and_the_spawn(
    tag: &'static str,
    test: &str,
    message: u64,
    close: impl Fn(&World) -> TestResult<()>,
) -> TestResult<World> {
    let mut world = World::new(tag, 1, true)?;
    world.spawn_controller(test, &[(MACHINE_PROBE_MS, NO_PROBE_MS)])?;
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    let refresh = world.root.join("hold-refresh-sum");
    let start = world.root.join("hold-start-sum");
    hold_call(&world, &refresh, INSTALLED_SUM)?;
    world.queue_message(message, &[push_offer(1, 7000 + message, "main", WORKFLOW)])?;
    wait_for("the digest read of the refresh", 60, || {
        std::path::PathBuf::from(format!("{}.reached", refresh.display())).exists()
    });
    hold_call(&world, &start, INSTALLED_SUM)?;
    std::fs::remove_file(&refresh)?;
    wait_for("the digest read of the start", 60, || {
        std::path::PathBuf::from(format!("{}.reached", start.display())).exists()
    });
    close(&world)?;
    std::fs::remove_file(&start)?;
    world.configure_orb("")?;
    Ok(world)
}

fn sandbox_calls(world: &World) -> usize {
    world
        .events()
        .iter()
        .filter(|event| event.is_orb("sandbox --profile job"))
        .count()
}

#[test]
fn a_drain_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = closed_between_the_gate_and_the_spawn(
        "T81",
        "launch_gate::a_drain_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox",
        81,
        |world| Ok(std::fs::write(world.state.join("drain"), "")?),
    )?;
    wait_for("the refused launch to be cleaned", 60, || {
        world
            .child_stderr()
            .contains("rust_runner_job=cleaned reservation=1")
    });
    assert_eq!(
        sandbox_calls(&world),
        0,
        "a sandbox started after the drain"
    );
    assert!(!world.child_stderr().contains("rust_runner_job=started"));
    assert!(!world.seen.join("1.jit").exists());
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

#[test]
fn a_stop_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = closed_between_the_gate_and_the_spawn(
        "T82",
        "launch_gate::a_stop_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox",
        82,
        |world| {
            world.stop()?;
            wait_for("the controller to observe the stop", 30, || {
                world.seen.join("stop-observed").exists()
            });
            Ok(())
        },
    )?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    assert_eq!(sandbox_calls(&world), 0, "a sandbox started after the stop");
    assert!(!world.child_stderr().contains("rust_runner_job=started"));
    assert!(!world.seen.join("1.jit").exists());
    Ok(())
}
