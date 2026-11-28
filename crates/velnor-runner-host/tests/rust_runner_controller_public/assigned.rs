// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::checks::{acquire_ids, assert_clean, runner_name};
use super::events::{Event, wait_for};
use super::fixtures::{
    TestResult, WORKFLOW, assigned, push_offer, with_acquire_returns, with_jit_failures,
};
use super::harness::World;

pub(super) fn goes_to_jit(test: &str) -> TestResult<()> {
    let offers = [with_acquire_returns(
        assigned(push_offer(1, 9901, "main", WORKFLOW)),
        "none",
    )];
    run(test, &offers)
}

pub(super) fn goes_to_jit_after_an_available_one(test: &str) -> TestResult<()> {
    let available = with_acquire_returns(push_offer(1, 9901, "main", WORKFLOW), "none");
    run(test, &[available.clone(), assigned(available)])
}

pub(super) fn goes_to_jit_after_two_assigned_copies(test: &str) -> TestResult<()> {
    let available = with_acquire_returns(push_offer(1, 9901, "main", WORKFLOW), "none");
    let copy = assigned(available.clone());
    run(test, &[available, copy.clone(), copy])
}

pub(super) fn never_goes_to_jit_from_an_unapproved_source(test: &str) -> TestResult<()> {
    let mut world = World::new("T43", 1, true)?;
    let offer = with_acquire_returns(
        assigned(push_offer(3, 2003, "not-allowed", WORKFLOW)),
        "none",
    );
    world.queue_message(99, &[offer])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the delete of message 99", 40, |events| {
        events
            .iter()
            .any(|event| event.label == "message.delete" && event.field("id") == "99")
    });
    assert_eq!(acquire_ids(&world), Vec::<String>::new());
    assert!(world.gh("jit").is_empty());
    assert!(!world.events().iter().any(Event::is_runner_start));
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

pub(super) fn gives_up_after_a_failed_jit(test: &str) -> TestResult<()> {
    let mut world = World::new("T43", 1, true)?;
    let offer = with_jit_failures(assigned(push_offer(1, 9901, "main", WORKFLOW)), 3);
    world.queue_message(99, &[offer])?;
    world.spawn_controller(test, &[])?;
    wait_for("the release of the slot of the job", 40, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=cleaned reservation=1 "))
    });
    let attempts = world.gh("jit");
    assert_eq!(
        attempts.len(),
        3,
        "the JIT request was not retried to its budget"
    );
    assert!(
        attempts
            .iter()
            .all(|attempt| attempt.field("status") == "500")
    );
    let events = world.events();
    assert!(!events.iter().any(|event| event.label == "acquire"));
    assert!(!events.iter().any(Event::is_runner_start));
    assert!(
        events.iter().any(|event| {
            event.label == "runner.delete" && event.field("name") == runner_name(1)
        })
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

pub(super) fn gives_up_after_a_failed_jit_following_an_acquire(test: &str) -> TestResult<()> {
    let mut world = World::new("T43", 1, true)?;
    let available = with_acquire_returns(push_offer(1, 9901, "main", WORKFLOW), "none");
    world.queue_message(98, &[available])?;
    let offer = with_jit_failures(assigned(push_offer(2, 9902, "main", WORKFLOW)), 3);
    world.queue_message(99, &[offer])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the delete of message 99", 40, |events| {
        events
            .iter()
            .any(|event| event.label == "message.delete" && event.field("id") == "99")
    });
    assert_eq!(acquire_ids(&world), vec!["1".to_string()]);
    let attempts = world.gh("jit");
    assert_eq!(
        attempts.len(),
        3,
        "the JIT request was not retried to its budget"
    );
    assert!(
        attempts
            .iter()
            .all(|attempt| attempt.field("status") == "500")
    );
    wait_for("the release of the slot of the job", 40, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=cleaned reservation=2 "))
    });
    let events = world.events();
    assert!(!events.iter().any(Event::is_runner_start));
    assert!(
        events.iter().any(|event| {
            event.label == "runner.delete" && event.field("name") == runner_name(2)
        })
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

pub(super) fn answers_each_acquire_with_its_own_jit(test: &str) -> TestResult<()> {
    let mut world = World::new("T43", 2, true)?;
    world.queue_message(98, &[push_offer(1, 9901, "main", WORKFLOW)])?;
    let offer = with_jit_failures(assigned(push_offer(2, 9902, "main", WORKFLOW)), 3);
    world.queue_message(99, &[offer])?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("the delete of message 99", 40, |events| {
        events
            .iter()
            .any(|event| event.label == "message.delete" && event.field("id") == "99")
    });
    wait_for("the release of the slot of the assigned job", 40, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=cleaned reservation=2 "))
    });
    let attempts = world.gh("jit");
    let statuses: Vec<&str> = attempts
        .iter()
        .map(|attempt| attempt.field("status"))
        .collect();
    assert_eq!(statuses, ["200", "500", "500", "500"]);
    world.stop()?;
    world.finish(30)?;
    Ok(())
}

fn run(test: &str, offers: &[serde_json::Value]) -> TestResult<()> {
    let mut world = World::new("T43", 1, true)?;
    world.queue_message(99, offers)?;
    world.spawn_controller(test, &[])?;
    world.wait_for_event("an acquire or a jit", 40, |events| {
        events
            .iter()
            .any(|event| event.label == "acquire" || event.label == "jit")
    });
    assert!(
        acquire_ids(&world).is_empty(),
        "an assigned offer was acquired: {:?}",
        acquire_ids(&world)
    );
    world.wait_for_event("the delete of message 99", 40, |events| {
        events
            .iter()
            .any(|event| event.label == "message.delete" && event.field("id") == "99")
    });
    wait_for("the release of the slot of the job", 40, || {
        world
            .child_stderr()
            .lines()
            .any(|line| line.starts_with("rust_runner_job=cleaned reservation=1 "))
    });
    assert_eq!(acquire_ids(&world), Vec::<String>::new());
    let events = world.events();
    let jits = world.gh("jit");
    assert_eq!(jits.len(), 1, "no single jit for the assigned offer");
    assert_eq!(
        events
            .iter()
            .filter(|event| event.is_runner_start())
            .count(),
        1
    );
    let delete = world.gh("message.delete");
    assert!(
        delete[0].seq > jits[0].seq,
        "message 99 was acknowledged before the jit"
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
