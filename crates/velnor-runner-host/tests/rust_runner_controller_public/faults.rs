// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde_json::{Value, json};
use velnor_runner_host::{Readiness, controller_readiness};

use super::checks::{assert_clean, jit_name, reservation};
use super::events::{process_exists, wait_for};
use super::fixtures::{TestResult, WORKFLOW, push_offer};
use super::harness::World;

const HELD: &str = "FAKE_RUNNER_HOLD=1\n";
const ESCAPING: &str = "FAKE_RUNNER_HOLD=1\nFAKE_RUNNER_ESCAPE=1\n";

fn registered_runners(world: &World) -> TestResult<usize> {
    let state: Value =
        serde_json::from_str(&std::fs::read_to_string(world.github.join("state.json"))?)?;
    Ok(state["runners"].as_array().map_or(0, Vec::len))
}

fn held_job(world: &mut World, test: &str, orb: &str) -> TestResult<(String, String)> {
    world.configure_orb(orb)?;
    world.queue_message(141, &[push_offer(1, 14_001, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the jit of the job", 60, |events| {
        events.iter().any(|event| event.label == "jit")
    });
    let name = jit_name(reservation(&world.gh("jit")[0]));
    wait_for("its stand-in and child", 20, || {
        world.pid_of(&name).is_some() && world.seen.join(format!("{name}.child")).exists()
    });
    let pid = world.pid_of(&name).ok_or("no pid")?;
    let child = std::fs::read_to_string(world.seen.join(format!("{name}.child")))?
        .trim()
        .to_owned();
    Ok((pid, child))
}

pub(super) fn degraded_session(test: &str) -> TestResult<()> {
    let mut world = World::new("T14", 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-expired"},
        "session.refresh": {"statuses": [500], "repeat_last": true, "until": "seen/release-expired"}
    }))?;
    world.spawn_controller(test, &[])?;
    wait_for("the session_failing heartbeat", 90, || {
        world.heartbeat_phase().as_deref() == Some("session_failing")
    });
    assert_eq!(controller_readiness(&world.state), Readiness::Degraded);
    wait_for("the third failed session refresh", 30, || {
        world.gh("session.refresh").len() >= 3
    });
    std::fs::write(world.seen.join("release-expired"), "")?;
    wait_for("the ready heartbeat after a good poll", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn cleans_up_after_an_error(test: &str) -> TestResult<()> {
    let mut world = World::new("T15", 1, true)?;
    let (pid, child) = held_job(&mut world, test, HELD)?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401], "repeat_last": false},
        "session.refreshed": {"replies": [{"patch": {"messageQueueUrl": "http://queue.invalid/messages"}}]}
    }))?;
    let exit = world.finish()?;
    assert!(exit.starts_with("Err("), "{exit}");
    wait_for("the runner process to end", 10, || {
        !process_exists(&pid) && !process_exists(&child)
    });
    assert_eq!(registered_runners(&world)?, 0, "a runner stayed registered");
    assert!(
        !world.gh("session.delete").is_empty(),
        "the session was never closed"
    );
    assert_eq!(std::fs::read_dir(world.work())?.count(), 0);
    assert_eq!(std::fs::read_dir(world.stage())?.count(), 0);
    Ok(())
}

pub(super) fn finishes_a_stop_after_a_handler_fails(test: &str) -> TestResult<()> {
    let mut world = World::new("T17", 1, true)?;
    held_job(&mut world, test, ESCAPING)?;
    let name = jit_name(reservation(&world.gh("jit")[0]));
    std::fs::write(world.seen.join("hold-refresh"), "")?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401], "repeat_last": false},
        "session.refreshed": {"replies": [{"patch": {"messageQueueUrl": "http://queue.invalid/messages"}}]}
    }))?;
    world.wait_for_event("the held session refresh", 30, |events| {
        events.iter().any(|event| event.label == "session.refresh")
    });
    world.stop()?;
    std::thread::sleep(Duration::from_secs(3));
    std::fs::write(world.seen.join("release-refresh"), "")?;
    let exit = world.finish()?;
    assert!(exit.starts_with("Err("), "{exit}");
    assert_eq!(registered_runners(&world)?, 0, "a runner stayed registered");
    assert!(
        !world.gh("session.delete").is_empty(),
        "the session was never closed"
    );
    world.release(&name)?;
    Ok(())
}

pub(super) fn leaves_everything_after_a_lost_lock(test: &str) -> TestResult<()> {
    let mut world = World::new("T16", 1, true)?;
    held_job(&mut world, test, HELD)?;
    std::fs::remove_file(world.state.join("daemon.lock"))?;
    let exit = world.finish()?;
    assert_eq!(exit, "Err(daemon lock held)", "{exit}");
    assert!(
        world.gh("session.delete").is_empty() && world.gh("runner.delete").is_empty(),
        "a controller that lost its daemon lock ran cleanup"
    );
    assert_eq!(registered_runners(&world)?, 1);
    Ok(())
}

fn degraded_then_recovered(world: &mut World) -> TestResult<()> {
    wait_for("the session_failing heartbeat", 60, || {
        world.heartbeat_phase().as_deref() == Some("session_failing")
    });
    assert_eq!(controller_readiness(&world.state), Readiness::Degraded);
    std::fs::write(world.seen.join("release-polls"), "")?;
    wait_for("the ready heartbeat after a real response", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

#[test]
fn rust_runner_controller_reports_failing_polls_as_degraded() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let mut world = World::new("T43", 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [500], "repeat_last": true, "until": "seen/release-polls"}
    }))?;
    world.spawn_controller(
        "faults::rust_runner_controller_reports_failing_polls_as_degraded",
        &[],
    )?;
    degraded_then_recovered(&mut world)?;
    assert!(world.gh("session.refresh").is_empty());
    Ok(())
}

#[test]
fn rust_runner_controller_reports_repeated_401_acknowledges_as_degraded() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let mut world = World::new("T44", 1, true)?;
    world.queue_message(91, &[push_offer(1, 9101, "main", WORKFLOW)])?;
    world.script_refusals(&json!({
        "message.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-polls"}
    }))?;
    world.spawn_controller(
        "faults::rust_runner_controller_reports_repeated_401_acknowledges_as_degraded",
        &[],
    )?;
    degraded_then_recovered(&mut world)?;
    assert!(world.gh("session.refresh").len() >= 3);
    assert_eq!(world.gh("jit").len(), 1);
    Ok(())
}

fn session_failing(world: &World) -> bool {
    world.heartbeat_phase().as_deref() == Some("session_failing")
}

fn successful_refreshes(world: &World) -> usize {
    world
        .gh("session.refresh")
        .iter()
        .filter(|event| event.field("status") == "200")
        .count()
}

#[test]
fn rust_runner_controller_recovers_once_a_refused_message_is_gone() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let mut world = World::new("T46", 1, true)?;
    world.queue_message(91, &[push_offer(1, 9101, "main", WORKFLOW)])?;
    world.script_refusals(&json!({
        "message.expired": {"statuses": [401], "repeat_last": true}
    }))?;
    world.spawn_controller(
        "faults::rust_runner_controller_recovers_once_a_refused_message_is_gone",
        &[],
    )?;
    wait_for("the session_failing heartbeat", 60, || {
        session_failing(&world)
    });
    for entry in std::fs::read_dir(world.github.join("messages"))? {
        std::fs::remove_file(entry?.path())?;
    }
    wait_for("the ready heartbeat after the message is gone", 60, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

fn degraded_by_refused_polls(
    test: &str,
    id: &'static str,
    statuses: &[i64],
    repeat_last: bool,
) -> TestResult<()> {
    let mut world = World::new(id, 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {
            "statuses": statuses,
            "repeat_last": repeat_last,
            "until": "seen/release-polls"
        }
    }))?;
    world.spawn_controller(&format!("faults::{test}"), &[])?;
    wait_for("three refreshes that succeed", 60, || {
        successful_refreshes(&world) >= 3
    });
    degraded_then_recovered(&mut world)?;
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn rust_runner_controller_reports_repeated_401_polls_as_degraded() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    degraded_by_refused_polls(
        "rust_runner_controller_reports_repeated_401_polls_as_degraded",
        "T47",
        &[401],
        true,
    )
}

#[test]
fn rust_runner_controller_backs_off_between_repeated_401_polls() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let mut world = World::new("T50", 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {
            "statuses": [401],
            "repeat_last": true,
            "until": "seen/release-polls"
        }
    }))?;
    world.spawn_controller(
        "faults::rust_runner_controller_backs_off_between_repeated_401_polls",
        &[],
    )?;
    wait_for("four refreshes that succeed", 90, || {
        successful_refreshes(&world) >= 4
    });
    let at: Vec<u64> = world
        .gh("session.refresh")
        .iter()
        .filter(|event| event.field("status") == "200")
        .map(|event| event.ms)
        .collect();
    assert!(
        at[1] - at[0] < 2000,
        "the refresh after the first 401 was delayed: {at:?}"
    );
    assert!(
        at[2] - at[1] >= 4500,
        "the refresh after the second consecutive 401 came too soon: {at:?}"
    );
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

#[test]
fn rust_runner_controller_reports_alternating_500_and_401_polls_as_degraded() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let statuses: Vec<i64> = [500, 401].into_iter().cycle().take(400).collect();
    degraded_by_refused_polls(
        "rust_runner_controller_reports_alternating_500_and_401_polls_as_degraded",
        "T48",
        &statuses,
        false,
    )
}

#[test]
fn rust_runner_controller_keeps_an_isolated_token_expiry_out_of_session_failing() -> TestResult<()>
{
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let mut world = World::new("T49", 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401, 500], "repeat_last": false}
    }))?;
    world.spawn_controller(
        "faults::rust_runner_controller_keeps_an_isolated_token_expiry_out_of_session_failing",
        &[],
    )?;
    wait_for("a refresh that succeeds", 60, || {
        successful_refreshes(&world) >= 1
    });
    let mut last = world.heartbeat_ms().unwrap_or_default();
    let mut advances = 0;
    let mut failing = false;
    wait_for("the ready heartbeat after real polls", 60, || {
        failing |= session_failing(&world);
        let now = world.heartbeat_ms().unwrap_or_default();
        if now > last {
            advances += 1;
            last = now;
        }
        advances >= 3 && world.heartbeat_phase().as_deref() == Some("ready")
    });
    assert!(
        !failing,
        "an isolated token expiry reported session_failing"
    );
    assert_eq!(controller_readiness(&world.state), Readiness::Ready);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
