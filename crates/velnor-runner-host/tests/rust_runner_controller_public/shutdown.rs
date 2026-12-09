// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use serde_json::json;

use super::checks::{
    acquire_ids, assert_clean, deleted_messages, jit_name, reservation, runner_name,
};
use super::events::{process_exists, wait_for};
use super::fixtures::{TestResult, WORKFLOW, push_offer};
use super::harness::World;

pub(super) fn run(test: &str) -> TestResult<()> {
    super::credentials::run(test)?;
    let mut world = World::new("T5", 1, true)?;
    world.configure_orb("FAKE_RUNNER_HOLD=1\n")?;
    world.script_refusals(&json!({"velnor-mac-1": {"statuses": [409], "repeat_last": false}}))?;
    world.queue_message(51, &[push_offer(1, 5001, "main", WORKFLOW)])?;
    world.queue_message(52, &[push_offer(2, 5002, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the jit of job 1", 40, |events| {
        events.iter().any(|event| event.label == "jit")
    });
    let job = reservation(&world.gh("jit")[0]);
    let name = jit_name(job);
    wait_for("the stand-in and its child", 20, || {
        world.pid_of(&name).is_some() && world.seen.join(format!("{name}.child")).exists()
    });
    let pid = world.pid_of(&name).ok_or("no pid")?;
    let child = std::fs::read_to_string(world.seen.join(format!("{name}.child")))?
        .trim()
        .to_owned();
    world.wait_for_event("the deferred message of offer 2", 30, |events| {
        events
            .iter()
            .any(|event| event.label == "poll" && event.field("returned") == "52")
    });
    let before = world.events().last().map_or(0, |event| event.seq);
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    wait_for("the stand-in and its child to end", 10, || {
        !process_exists(&pid) && !process_exists(&child)
    });
    assert!(!world.work().join(job.to_string()).exists());
    assert!(!world.stage().join(job.to_string()).exists());
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(world.github.join("state.json"))?)?;
    assert_eq!(state["runners"].as_array().map(Vec::len), Some(0));
    let events = world.events();
    let session = events
        .iter()
        .rfind(|event| event.label == "session.delete")
        .ok_or("no session delete")?;
    let ps = events
        .iter()
        .find(|event| event.seq > before && event.is_orb("ps -eo"))
        .ok_or("no ps after the stop")?;
    let removals: Vec<&str> = events
        .iter()
        .filter(|event| event.label == "runner.delete" && event.field("name") == runner_name(job))
        .map(|event| event.field("status"))
        .collect();
    assert_eq!(
        removals,
        ["409", "204"],
        "the refused removal must be retried until it succeeds"
    );
    let removal = events
        .iter()
        .rfind(|event| event.label == "runner.delete" && event.field("name") == runner_name(job))
        .ok_or("no runner removal")?;
    assert!(ps.seq < session.seq && removal.seq < session.seq);
    assert_eq!(events.last().map(|event| event.seq), Some(session.seq));
    assert!(!deleted_messages(&world).contains(&"52".to_owned()));
    assert!(
        events
            .iter()
            .all(|event| event.label != "acquire" || event.seq < before)
    );
    assert_clean(&world, "1");
    drop(world);
    launching(test)
}

fn launching(test: &str) -> TestResult<()> {
    let mut world = World::new("T5b", 1, true)?;
    std::fs::write(world.seen.join("hold-acquire"), "")?;
    world.queue_message(53, &[push_offer(1, 5301, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the held acquire", 40, |events| {
        events.iter().any(|event| event.label == "acquire")
    });
    let held = world.events().last().map_or(0, |event| event.seq);
    world.stop()?;
    let stopped = Instant::now();
    world.wait_for_event_unless(
        "the job deadline to pass with the acquire still in flight",
        40,
        |_| stopped.elapsed() > Duration::from_secs(17),
        |events| {
            events
                .iter()
                .any(|event| event.seq > held && event.label == "runner.list")
                .then(|| "the proof of a launching slot began before its acquire ended".to_owned())
        },
    );
    std::fs::write(world.seen.join("release-acquire"), "")?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let events = world.events();
    let created = events
        .iter()
        .find(|event| event.label == "jit")
        .ok_or("the late acquire never created its runner")?;
    let removal = events
        .iter()
        .rfind(|event| event.label == "runner.delete" && event.field("name") == runner_name(1))
        .ok_or("the runner of the late acquire was never removed")?;
    assert!(removal.seq > created.seq);
    let state: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(world.github.join("state.json"))?)?;
    assert_eq!(state["runners"].as_array().map(Vec::len), Some(0));
    Ok(())
}

pub(super) fn closes_sessions_under_one_deadline(test: &str) -> TestResult<()> {
    let mut world = World::new("T5c", 1, true)?;
    std::fs::write(world.seen.join("hold-session"), "")?;
    world.spawn_controller(test, &[])?;
    wait_for("the ready heartbeat", 40, || {
        world.heartbeat_phase().as_deref() == Some("ready")
    });
    world.stop()?;
    wait_for(
        "the controller to return while the session close hangs",
        25,
        || {
            std::fs::read_to_string(world.root.join("child.out"))
                .is_ok_and(|text| text.contains("CONTROLLER_EXIT"))
        },
    );
    std::fs::write(world.seen.join("release-session"), "")?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    Ok(())
}

pub(super) fn proves_a_job_that_will_not_stop(test: &str) -> TestResult<()> {
    let mut world = World::new("T5d", 1, true)?;
    world.configure_orb("FAKE_RUNNER_HOLD=1\nFAKE_RUNNER_ESCAPE=1\n")?;
    world.queue_message(54, &[push_offer(1, 5401, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the jit of the job", 40, |events| {
        events.iter().any(|event| event.label == "jit")
    });
    let job = reservation(&world.gh("jit")[0]);
    let name = jit_name(job);
    wait_for("the stand-in and its child", 20, || {
        world.pid_of(&name).is_some() && world.seen.join(format!("{name}.child")).exists()
    });
    world.stop()?;
    assert_eq!(world.finish()?, "Ok(Shutdown)");
    let removed = world.events().iter().any(|event| {
        event.label == "runner.delete"
            && event.field("name") == runner_name(job)
            && event.field("status") == "204"
    });
    assert!(
        removed,
        "the runner of a job that would not stop was never removed"
    );
    assert!(!world.work().join(job.to_string()).exists());
    assert!(!world.stage().join(job.to_string()).exists());
    world.release(&name)?;
    Ok(())
}

const STALLED: &str = "FAKE_RUNNER_HOLD=1\nFAKE_RUNNER_ESCAPE=1\n";
const STALLED_CLEANUP: &str = "FAKE_RUNNER_HOLD=1\nFAKE_RUNNER_ESCAPE=1\nFAKE_CLEANUP_WEDGE=1\n";

pub(super) fn stop_gives_up_on_each_stalled_reservation(test: &str) -> TestResult<()> {
    let mut world = World::new("T5e", 2, true)?;
    world.configure_orb(STALLED)?;
    world.queue_message(57, &[push_offer(1, 5701, "main", WORKFLOW)])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the jit of the job", 40, |events| {
        events.iter().any(|event| event.label == "jit")
    });
    let name = jit_name(reservation(&world.gh("jit")[0]));
    wait_for("the stand-in and its child", 20, || {
        world.pid_of(&name).is_some() && world.seen.join(format!("{name}.child")).exists()
    });
    std::fs::write(world.seen.join("hold-acquire"), "")?;
    world.queue_message(58, &[push_offer(2, 5702, "main", WORKFLOW)])?;
    wait_for("the held acquire of the second offer", 40, || {
        acquire_ids(&world).len() == 2
    });
    world.configure_orb(STALLED_CLEANUP)?;
    let stopped = Instant::now();
    world.stop()?;
    wait_for(
        "the controller to return",
        velnor_runner_host::CONTROLLER_STOP_BUDGET.as_secs() + 60,
        || {
            std::fs::read_to_string(world.root.join("child.out"))
                .is_ok_and(|text| text.contains("CONTROLLER_EXIT"))
        },
    );
    println!("the stop took {:?}", stopped.elapsed());
    let stderr = world.child_stderr();
    for id in acquire_ids(&world) {
        assert!(
            stderr.contains(&format!("stopping with reservation {id} unsettled"))
                || stderr.contains(&format!("rust_runner_job=ended reservation={id} ")),
            "the stop neither gave up on reservation {id} nor saw it end: {stderr}"
        );
    }
    std::fs::write(world.seen.join("release-acquire"), "")?;
    world.release(&name)?;
    world.finish()?;
    Ok(())
}
