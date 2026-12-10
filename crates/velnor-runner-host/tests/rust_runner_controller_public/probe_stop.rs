use std::os::unix::fs::PermissionsExt;

use crate::child::{self, MACHINE_PROBE_MS};
use crate::child_root;
use crate::events::{Event, wait_for};
use crate::fixtures::{TestResult, WORKFLOW, push_offer};
use crate::harness::World;

fn replace_host_runner(world: &World) -> TestResult<()> {
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, "a different runner build")?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    Ok(())
}

fn held(world: &World, name: &str) -> TestResult<(std::path::PathBuf, std::path::PathBuf)> {
    let _ = name;
    replace_host_runner(world)?;
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL=set -e; umask 077\n",
        hold.display()
    ))?;
    Ok((hold, reached))
}

#[test]
fn probe_a_stop_during_refresh_must_not_start_the_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T91", 1, true)?;
    world.spawn_controller(
        "probe_stop::probe_a_stop_during_refresh_must_not_start_the_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("ready", 60, || world.heartbeat_phase().as_deref() == Some("ready"));
    let (hold, reached) = held(&world, "a")?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("refresh reached guest", 60, || reached.exists());
    let observed = world.seen.join("stop-observed");
    world.stop()?;
    wait_for("stop observed", 30, || observed.exists());
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    let finished = world.finish()?;
    let events = world.events();
    let started = events.iter().any(Event::is_runner_start);
    let delivered = world.seen.join("1.jit").exists();
    eprintln!("PROBE_A finish={finished} runner_started={started} jit_delivered={delivered}");
    eprintln!("{}", world.child_stderr());
    assert!(!started && !delivered, "job started in the sandbox after stop was requested");
    Ok(())
}

#[test]
fn probe_b_stop_timeout_leaves_unsupervised_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T92", 1, true)?;
    world.spawn_controller(
        "probe_stop::probe_b_stop_timeout_leaves_unsupervised_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("ready", 60, || world.heartbeat_phase().as_deref() == Some("ready"));
    let (hold, reached) = held(&world, "b")?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("refresh reached guest", 60, || reached.exists());
    world.stop()?;
    std::thread::sleep(std::time::Duration::from_secs(40));
    eprintln!("PROBE_B stderr_40s_after_stop={:?}", world.child_stderr());
    let before = world.seen.join("1.jit").exists();
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    std::thread::sleep(std::time::Duration::from_secs(5));
    let events = world.events();
    let started = events.iter().any(Event::is_runner_start);
    let delivered = world.seen.join("1.jit").exists();
    let finished = world.finish();
    eprintln!("PROBE_B before_release_jit={before} after_release runner_started={started} jit_delivered={delivered} finish={finished:?}");
    eprintln!("{}", world.child_stderr());
    assert!(!started && !delivered, "job started in sandbox after the controller declared the reservation cleaned");
    Ok(())
}

const SHA_CALL: &str = "sha256sum /var/lib/velnor/bin/velnor-runner";

fn hold_sha(world: &World, skip: u32, cap_ms: u32) -> TestResult<(std::path::PathBuf, std::path::PathBuf)> {
    let hold = world.root.join("guest-hold");
    let reached = world.root.join("guest-hold.reached");
    std::fs::remove_file(&reached).ok();
    std::fs::remove_file(world.root.join("guest-hold.count")).ok();
    std::fs::write(&hold, "")?;
    world.configure_orb(&format!(
        "FAKE_ORB_GUEST_HOLD={}\nFAKE_ORB_GUEST_HOLD_CALL={SHA_CALL}\nFAKE_ORB_GUEST_HOLD_SKIP={skip}\nFAKE_ORB_GUEST_HOLD_CAP_MS={cap_ms}\n",
        hold.display()
    ))?;
    Ok((hold, reached))
}

#[test]
fn probe_c_stop_between_gate_and_spawn_must_not_start_the_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T93", 1, true)?;
    world.spawn_controller(
        "probe_stop::probe_c_stop_between_gate_and_spawn_must_not_start_the_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("ready", 60, || world.heartbeat_phase().as_deref() == Some("ready"));
    let (hold, reached) = hold_sha(&world, 1, 60_000)?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("start_job's installed-digest call (after the gate) reached the guest", 60, || reached.exists());
    let observed = world.seen.join("stop-observed");
    world.stop()?;
    wait_for("stop observed", 30, || observed.exists());
    std::thread::sleep(std::time::Duration::from_secs(2));
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    let finished = world.finish()?;
    let started = world.events().iter().any(Event::is_runner_start);
    let delivered = world.seen.join("1.jit").exists();
    eprintln!("PROBE_C finish={finished} runner_started={started} jit_delivered={delivered}");
    eprintln!("{}", world.child_stderr());
    assert!(!started && !delivered, "sandbox started and the JIT was delivered after stop was requested");
    Ok(())
}

#[test]
fn probe_d_drain_between_gate_and_spawn_must_not_start_the_job() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T94", 1, true)?;
    world.spawn_controller(
        "probe_stop::probe_d_drain_between_gate_and_spawn_must_not_start_the_job",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("ready", 60, || world.heartbeat_phase().as_deref() == Some("ready"));
    let (hold, reached) = hold_sha(&world, 1, 60_000)?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("start_job's installed-digest call (after the gate) reached the guest", 60, || reached.exists());
    std::fs::write(world.state.join("drain"), "")?;
    std::thread::sleep(std::time::Duration::from_secs(3));
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    wait_for("the reservation to end", 60, || {
        world.child_stderr().contains("rust_runner_job=ended reservation=1")
    });
    let started = world.events().iter().any(Event::is_runner_start);
    let delivered = world.seen.join("1.jit").exists();
    world.stop()?;
    let finished = world.finish()?;
    eprintln!("PROBE_D finish={finished} runner_started={started} jit_delivered={delivered}");
    eprintln!("{}", world.child_stderr());
    assert!(!started && !delivered, "sandbox started and the JIT was delivered after a drain was requested");
    Ok(())
}

#[test]
fn probe_e_stop_must_finish_within_the_published_budget_when_a_launch_is_slow() -> TestResult<()> {
    if let Some(root) = child_root() {
        return child::run(&root);
    }
    let mut world = World::new("T95", 1, true)?;
    world.spawn_controller(
        "probe_stop::probe_e_stop_must_finish_within_the_published_budget_when_a_launch_is_slow",
        &[(MACHINE_PROBE_MS, "3600000")],
    )?;
    wait_for("ready", 60, || world.heartbeat_phase().as_deref() == Some("ready"));
    let (hold, reached) = hold_sha(&world, 0, 55_000)?;
    world.queue_message(74, &[push_offer(1, 7401, "main", WORKFLOW)])?;
    wait_for("first slow guest call", 60, || reached.exists());
    let stopped_at = std::time::Instant::now();
    world.stop()?;
    let budget = velnor_runner_host::CONTROLLER_STOP_BUDGET;
    let out = world.root.join("child.out");
    let exited = loop {
        if std::fs::read_to_string(&out).unwrap_or_default().contains("CONTROLLER_EXIT") {
            break true;
        }
        if stopped_at.elapsed() > budget + std::time::Duration::from_secs(5) {
            break false;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    let elapsed = stopped_at.elapsed();
    std::fs::remove_file(&hold)?;
    world.configure_orb("")?;
    let _ = world.finish();
    eprintln!("PROBE_E budget={budget:?} controller_exited_within_budget={exited} elapsed_at_check={elapsed:?}");
    eprintln!("{}", world.child_stderr());
    assert!(exited, "the controller was still stopping {elapsed:?} after the stop request; CONTROLLER_STOP_BUDGET is {budget:?}");
    Ok(())
}
