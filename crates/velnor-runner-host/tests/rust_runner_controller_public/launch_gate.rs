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

    fn sandboxes(&self) -> usize {
        self.world
            .events()
            .iter()
            .filter(|event| event.is_orb("sandbox --profile job"))
            .count()
    }
}

fn held_refresh(tag: &'static str, test: &str, message: u64) -> TestResult<Held> {
    let mut world = World::new(tag, 1, true)?;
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
