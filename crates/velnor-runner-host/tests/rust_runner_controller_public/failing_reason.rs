// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};
use velnor_runner_host::{controller_held, controller_readiness, doctor_json, status_json};

use super::checks::jit_name;
use super::events::wait_for;
use super::fixtures::{TestResult, WORKFLOW, push_offer};
use super::harness::World;
use super::runners::{failed, held, proven, queue};

const FAILING: &str = "FAKE_RUNNER_EXIT=1\n";
const HELD: &str = "FAKE_RUNNER_HOLD=1\n";

fn documents(world: &World) -> TestResult<(Value, Value)> {
    let readiness = controller_readiness(&world.state);
    let held = controller_held(&world.state);
    let status = serde_json::from_str(&status_json(readiness, "0", held.as_ref()))?;
    let doctor = serde_json::from_str(&doctor_json(readiness, false, held.as_ref()))?;
    Ok((status, doctor))
}

fn assert_degraded(world: &World, parts: &[&str]) -> TestResult<()> {
    let (status, doctor) = documents(world)?;
    for document in [&status, &doctor] {
        assert_eq!(document["state"], "degraded", "{document}");
        assert_eq!(document["held"]["connection"], "lab", "{document}");
        let reason = document["held"]["reason"].as_str().unwrap_or("");
        for part in parts {
            assert!(
                reason.contains(part),
                "held reason {reason:?} did not contain {part}"
            );
        }
    }
    Ok(())
}

fn assert_ready_omits_failure(world: &World) -> TestResult<()> {
    let (status, doctor) = documents(world)?;
    for document in [&status, &doctor] {
        assert_eq!(document["state"], "ready", "{document}");
        assert!(
            document.get("held").is_none(),
            "ready document still names a failure: {document}"
        );
    }
    Ok(())
}

fn phase(world: &World, what: &str, seconds: u64) {
    wait_for(what, seconds, || {
        world.heartbeat_phase().as_deref() == Some(what)
    });
}

fn replace_binary(world: &World) -> TestResult<()> {
    let staging = world.root.join("host-runner.next");
    std::fs::write(&staging, "a different runner build")?;
    std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(staging, world.root.join("host-runner"))?;
    Ok(())
}

pub(super) fn session(test: &str) -> TestResult<()> {
    let mut world = World::new("T3809s", 1, true)?;
    world.script_refusals(&json!({
        "poll.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-expired"},
        "session.refresh": {"statuses": [500], "repeat_last": true, "until": "seen/release-expired"}
    }))?;
    world.spawn_controller(test, &[])?;
    phase(&world, "session_failing", 90);
    assert_degraded(&world, &["effect uncertain"])?;
    std::fs::write(world.seen.join("release-expired"), "")?;
    phase(&world, "ready", 60);
    assert_ready_omits_failure(&world)?;
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn runner(test: &str) -> TestResult<()> {
    let mut world = World::new("T3809r", 1, true)?;
    world.configure_orb(FAILING)?;
    queue(&world, 1)?;
    world.spawn_controller(test, &[])?;
    proven(&world, failed(&world, 1));
    queue(&world, 2)?;
    proven(&world, failed(&world, 2));
    queue(&world, 3)?;
    proven(&world, failed(&world, 3));
    phase(&world, "runner_failing", 30);
    assert_degraded(&world, &["exited", "1"])?;
    world.configure_orb(HELD)?;
    queue(&world, 4)?;
    replace_binary(&world)?;
    let fourth = held(&world, 4);
    phase(&world, "ready", 30);
    assert_ready_omits_failure(&world)?;
    world.release(&jit_name(fourth))?;
    proven(&world, fourth);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn acknowledge(test: &str) -> TestResult<()> {
    let mut world = World::new("T3809a", 1, true)?;
    world.queue_message(91, &[push_offer(1, 9101, "main", WORKFLOW)])?;
    world.script_refusals(&json!({
        "message.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-ack"}
    }))?;
    world.spawn_controller(test, &[])?;
    phase(&world, "session_failing", 90);
    let refusal = latest_refusal(&world);
    assert!(refusal > 0, "no acknowledge 401");
    wait_for("a heartbeat inside the acknowledge deferral", 8, || {
        inside_deferral(&world, refusal)
    });
    assert_acknowledge_held(&world)?;
    world.script_refusals(&json!({
        "message.expired": {"statuses": [401], "repeat_last": true, "until": "seen/release-ack"},
        "poll.expired": {"statuses": [500], "repeat_last": false}
    }))?;
    world.wait_for_event("the single poll 500", 30, |events| {
        events
            .iter()
            .any(|event| event.label == "poll" && event.field("returned") == "expired")
    });
    after_poll_failure(&world);
    assert_acknowledge_held(&world)?;
    let deletes = world.gh("message.delete");
    assert!(
        deletes.iter().any(|event| event.field("status") == "401"),
        "acknowledge was not still refused: {deletes:?}"
    );
    assert!(
        deletes.iter().all(|event| event.field("status") != "204"),
        "the message was deleted before the reason was read: {deletes:?}"
    );
    std::fs::write(world.seen.join("release-ack"), "")?;
    world.wait_for_event("the delete that succeeds", 60, |events| {
        events
            .iter()
            .any(|event| event.label == "message.delete" && event.field("status") == "204")
    });
    phase(&world, "ready", 60);
    assert_ready_omits_failure(&world)?;
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

fn assert_acknowledge_held(world: &World) -> TestResult<()> {
    let (status, doctor) = documents(world)?;
    for document in [&status, &doctor] {
        assert_eq!(document["state"], "degraded", "{document}");
        assert_eq!(document["held"]["connection"], "lab", "{document}");
        assert_eq!(document["held"]["step"], "acknowledge", "{document}");
        let reason = document["held"]["reason"].as_str().unwrap_or("");
        assert!(
            reason.contains("unauthorized"),
            "held reason {reason:?} did not contain unauthorized"
        );
        assert!(
            !reason.contains("effect uncertain"),
            "held reason {reason:?} replaced the acknowledge failure"
        );
    }
    Ok(())
}

fn latest_refusal(world: &World) -> u64 {
    world
        .gh("message.delete")
        .into_iter()
        .filter(|event| event.field("status") == "401")
        .map(|event| event.ms)
        .max()
        .unwrap_or(0)
}

fn inside_deferral(world: &World, refusal: u64) -> bool {
    let Some(beat) = world.heartbeat_ms() else {
        return false;
    };
    if beat >= refusal.saturating_add(5000) {
        return false;
    }
    world
        .gh("poll")
        .iter()
        .filter(|event| event.field("returned") == "none" && event.ms > refusal && event.ms < beat)
        .count()
        >= 2
}

fn after_poll_failure(world: &World) {
    std::thread::sleep(std::time::Duration::from_millis(500));
    let seen = world.heartbeat_ms().unwrap_or(0);
    wait_for("the heartbeat after the poll failure", 8, || {
        world.heartbeat_ms().is_some_and(|beat| beat > seen)
    });
}

pub(super) fn ready(test: &str) -> TestResult<()> {
    let mut world = World::new("T3809h", 1, true)?;
    world.spawn_controller(test, &[])?;
    phase(&world, "ready", 90);
    assert_ready_omits_failure(&world)?;
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}
