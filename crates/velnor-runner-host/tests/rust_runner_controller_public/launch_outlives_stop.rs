// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::wait_for;
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

const STAGE_WRITE: &str = "set -e; umask 077";
const INSTALLED_SUM: &str = "sha256sum /var/lib/velnor/bin/velnor-runner";

fn hold_on(world: &World, hold: &Path, call: &str) -> TestResult<()> {
    std::fs::write(hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL={call}\n",
        hold.display()
    ))
}

fn reached(hold: &Path) -> PathBuf {
    PathBuf::from(format!("{}.reached", hold.display()))
}

fn ready(world: &mut World, test: &str) {
    world
        .spawn_controller(test, &[(MACHINE_PROBE_MS, "3600000")])
        .expect("spawn");
    wait_for("the ready heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
}

fn replace_host_runner(world: &World) -> TestResult<()> {
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, "a different runner build")?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    Ok(())
}

fn sandbox_calls(world: &World) -> Vec<u64> {
    world
        .events()
        .iter()
        .filter(|event| event.is_orb("sandbox --profile job"))
        .map(|event| event.seq)
        .collect()
}

fn report(world: &World) {
    for line in world.child_stderr().lines().filter(|line| {
        line.contains("reservation") || line.contains("refused") || line.contains("unsettled")
    }) {
        eprintln!("PROBE child stderr: {}", &line[..line.len().min(160)]);
    }
    for event in world.events() {
        if event.is_orb("sandbox") || event.label == "runner.delete" || event.label == "session.delete" {
            eprintln!("PROBE event seq={} label={} sandbox={}", event.seq, event.label, event.is_orb("sandbox --profile job"));
        }
    }
    eprintln!("PROBE 1.jit in the guest: {}", world.seen.join("1.jit").exists());
}

fn closed_after_the_gate(world: &mut World, message: u64, close: impl Fn(&World) -> TestResult<()>) -> TestResult<Vec<u64>> {
    let first = world.root.join("hold-before-gate");
    let second = world.root.join("hold-after-gate");
    hold_on(world, &first, INSTALLED_SUM)?;
    world.queue_message(message, &[push_offer(1, 7000 + message, "main", WORKFLOW)])?;
    wait_for("the refresh digest (before the gate)", 60, || reached(&first).exists());
    hold_on(world, &second, INSTALLED_SUM)?;
    std::fs::remove_file(&first)?;
    wait_for("the start_job digest (after the gate)", 60, || reached(&second).exists());
    let before = sandbox_calls(world);
    eprintln!("PROBE sandbox calls before admission closed: {before:?}");
    close(world)?;
    std::thread::sleep(Duration::from_secs(3));
    std::fs::remove_file(&second)?;
    world.configure_orb("")?;
    Ok(before)
}

#[test]
fn a_drain_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T81", 1, true)?;
    ready(&mut world, "launch_outlives_stop::a_drain_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox");
    closed_after_the_gate(&mut world, 81, |world| {
        Ok(std::fs::write(world.state.join("drain"), "")?)
    })?;
    wait_for("the reservation to settle", 60, || {
        let stderr = world.child_stderr();
        stderr.contains("rust_runner_job=cleaned reservation=1")
            || stderr.contains("rust_runner_job=started reservation=1")
    });
    std::thread::sleep(Duration::from_secs(2));
    report(&world);
    let sandboxes = sandbox_calls(&world);
    world.stop()?;
    let _ = world.finish();
    assert!(sandboxes.is_empty(), "a sandbox started after the drain was requested: {sandboxes:?}");
    Ok(())
}

#[test]
fn a_stop_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T82", 1, true)?;
    ready(&mut world, "launch_outlives_stop::a_stop_between_the_gate_and_the_spawn_keeps_the_job_out_of_the_sandbox");
    let stopped_at = Instant::now();
    closed_after_the_gate(&mut world, 82, |world| {
        world.stop()?;
        wait_for("the controller to observe the stop", 30, || {
            world.seen.join("stop-observed").exists()
        });
        Ok(())
    })?;
    let finished = world.finish();
    eprintln!("PROBE finish {finished:?} after {:?}", stopped_at.elapsed());
    report(&world);
    let sandboxes = sandbox_calls(&world);
    assert!(sandboxes.is_empty(), "a sandbox started after the stop was observed: {sandboxes:?}");
    Ok(())
}

#[test]
fn a_launch_that_outlives_the_stop_window_never_reaches_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T75", 1, true)?;
    ready(&mut world, "launch_outlives_stop::a_launch_that_outlives_the_stop_window_never_reaches_the_sandbox");
    replace_host_runner(&world)?;
    let hold = world.root.join("guest-hold");
    hold_on(&world, &hold, STAGE_WRITE)?;
    world.queue_message(75, &[push_offer(1, 7501, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || reached(&hold).exists());
    let held_at = Instant::now();
    world.stop()?;
    std::thread::sleep(Duration::from_secs(40));
    let out = std::fs::read_to_string(world.root.join("child.out")).unwrap_or_default();
    let cleaned_while_held = world.child_stderr().contains("cleaned reservation=1");
    eprintln!(
        "PROBE after {:?} held: exited={} cleaned={cleaned_while_held}",
        held_at.elapsed(),
        out.contains("CONTROLLER_EXIT")
    );
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    let finished = world.finish();
    eprintln!("PROBE finish {finished:?} after {:?}", held_at.elapsed());
    report(&world);
    let sandboxes = sandbox_calls(&world);
    assert!(!cleaned_while_held, "cleaned before the launch task returned");
    assert!(sandboxes.is_empty(), "a sandbox started after the stop: {sandboxes:?}");
    Ok(())
}

#[test]
fn a_drain_requested_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T76", 1, true)?;
    ready(&mut world, "launch_outlives_stop::a_drain_requested_during_the_launch_refresh_keeps_the_job_out_of_the_sandbox");
    replace_host_runner(&world)?;
    let hold = world.root.join("guest-hold");
    hold_on(&world, &hold, STAGE_WRITE)?;
    world.queue_message(76, &[push_offer(1, 7601, "main", WORKFLOW)])?;
    wait_for("the launch refresh to reach the guest", 60, || reached(&hold).exists());
    std::fs::write(world.state.join("drain"), "")?;
    std::thread::sleep(Duration::from_secs(3));
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    wait_for("the reservation to settle", 60, || {
        let stderr = world.child_stderr();
        stderr.contains("rust_runner_job=started reservation=1")
            || stderr.contains("rust_runner_job=cleaned reservation=1")
    });
    std::thread::sleep(Duration::from_secs(2));
    report(&world);
    let sandboxes = sandbox_calls(&world);
    world.stop()?;
    let _ = world.finish();
    assert!(sandboxes.is_empty(), "a sandbox started after the drain: {sandboxes:?}");
    Ok(())
}
