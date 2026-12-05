// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::checks::{acquire_ids, assert_clean, deleted_messages};
use super::child::REDELIVERY_MS;
use super::events::Event;
use super::fixtures::{
    TestResult, WORKFLOW, padded, pull_offer, push_offer, repository_pull_request_host_toml,
};
use super::harness::World;

const DEFERRED_UNREADABLE: &str = "source_admission=deferred reason=source_response_unreadable";
const BLOCKED_UNREADABLE: &str = "source_admission=blocked reason=source_response_unreadable";
const DEFERRED_UNAVAILABLE: &str = "source_admission=deferred reason=source_api_unavailable";
const FAST_REDELIVERY: [(&str, &str); 1] = [(REDELIVERY_MS, "1500")];
const BUDGET: u64 = 90;

fn deleted_message(events: &[Event], id: &str) -> bool {
    events
        .iter()
        .any(|event| event.label == "message.delete" && event.field("id") == id)
}

fn admissions(world: &World) -> Vec<String> {
    world
        .child_stderr()
        .lines()
        .filter(|line| line.starts_with("source_admission="))
        .map(str::to_owned)
        .collect()
}

fn unreadable_pull_requests(replies: usize) -> Value {
    json!({"pull.get": {"after_session": true, "replies": vec![json!({"raw": "not json"}); replies]}})
}

fn deliveries(events: &[Event], id: &str) -> usize {
    events
        .iter()
        .filter(|event| event.label == "poll" && event.field("returned") == id)
        .count()
}

fn unreadable_runs(replies: usize) -> Value {
    json!({"run.get": {"after_session": true, "replies": vec![json!({"raw": "not json"}); replies]}})
}

fn deferred_then_blocked(deferred: usize, blocked: usize) -> Vec<String> {
    let mut expected = vec![DEFERRED_UNREADABLE.to_owned(); deferred];
    expected.extend(vec![BLOCKED_UNREADABLE.to_owned(); blocked]);
    expected
}

#[test]
fn an_unreadable_pull_request_answer_defers_the_offer_and_the_redelivery_is_admitted()
-> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::an_unreadable_pull_request_answer_defers_the_offer_and_the_redelivery_is_admitted";
    let mut world = World::new("T2d", 1, true)?;
    world.write_host_toml_text(&repository_pull_request_host_toml()?)?;
    world.script_refusals(
        &json!({"pull.get": {"after_session": true, "replies": [{"raw": "not json"}]}}),
    )?;
    world.queue_message(41, &[pull_offer(1, 4001, 7, None)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the pull request offer to be acquired after its redelivery",
        BUDGET,
        |_| acquire_ids(&world) == ["1"],
        |events| {
            let acquired = events.iter().any(|event| event.label == "acquire");
            (deleted_message(events, "41") && !acquired)
                .then(|| "message 41 was deleted although its check was unreadable".to_owned())
        },
    );
    let reads = world.gh("pull.get");
    assert!(reads.len() >= 2, "{reads:?}");
    assert_eq!(reads[0].field("unreadable"), "true");
    assert!(
        world
            .child_stderr()
            .lines()
            .any(|line| line == DEFERRED_UNREADABLE)
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn an_oversized_workflow_is_refused_at_once_and_never_deferred() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::an_oversized_workflow_is_refused_at_once_and_never_deferred";
    let mut world = World::new("T2e", 1, true)?;
    let workflow = padded(WORKFLOW, 300 * 1024);
    world.queue_message(51, &[push_offer(1, 5101, "main", &workflow)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the delete of the refused message 51",
        BUDGET,
        |events| deleted_message(events, "51"),
        |_| {
            admissions(&world)
                .iter()
                .any(|line| line.starts_with("source_admission=deferred"))
                .then(|| "an oversized workflow was deferred".to_owned())
        },
    );
    assert!(world.gh("acquire").is_empty());
    assert_eq!(
        admissions(&world),
        ["source_admission=blocked reason=identity"]
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn a_persistently_unreadable_pull_request_answer_is_final_after_twelve_deliveries() -> TestResult<()>
{
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test =
        "deferral::a_persistently_unreadable_pull_request_answer_is_final_after_twelve_deliveries";
    let mut world = World::new("T2f", 1, true)?;
    world.write_host_toml_text(&repository_pull_request_host_toml()?)?;
    world.script_refusals(&unreadable_pull_requests(40))?;
    world.queue_message(41, &[pull_offer(1, 4001, 7, None)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the delete of message 41 after its twelfth deferral",
        BUDGET,
        |events| deleted_message(events, "41"),
        |events| {
            let seen = deliveries(events, "41");
            (seen > 13 && !deleted_message(events, "41"))
                .then(|| format!("{seen} deliveries and the message is still deferred"))
        },
    );
    assert!(world.gh("acquire").is_empty());
    assert_eq!(deliveries(&world.events(), "41"), 13);
    assert_eq!(admissions(&world), deferred_then_blocked(12, 1));
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn a_message_with_two_unreadable_offers_is_final_after_twelve_deliveries() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::a_message_with_two_unreadable_offers_is_final_after_twelve_deliveries";
    let mut world = World::new("T2g", 1, true)?;
    world.write_host_toml_text(&repository_pull_request_host_toml()?)?;
    world.script_refusals(&unreadable_pull_requests(80))?;
    world.queue_message(
        41,
        &[pull_offer(1, 4001, 7, None), pull_offer(2, 4002, 8, None)],
    )?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the delete of message 41 after its twelfth delivery",
        BUDGET,
        |events| deleted_message(events, "41"),
        |events| {
            let seen = deliveries(events, "41");
            (seen > 13 && !deleted_message(events, "41"))
                .then(|| format!("{seen} deliveries and the message is still deferred"))
        },
    );
    assert!(world.gh("acquire").is_empty());
    assert_eq!(deliveries(&world.events(), "41"), 13);
    assert_eq!(world.gh("message.delete").len(), 1);
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn two_persistently_unreadable_messages_each_go_final_after_twelve_deliveries() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test =
        "deferral::two_persistently_unreadable_messages_each_go_final_after_twelve_deliveries";
    let mut world = World::new("T2h", 1, true)?;
    world.write_host_toml_text(&repository_pull_request_host_toml()?)?;
    world.script_refusals(&unreadable_pull_requests(80))?;
    world.queue_message(41, &[pull_offer(1, 4001, 7, None)])?;
    world.queue_message(42, &[pull_offer(2, 4002, 8, None)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the delete of both messages after their twelfth delivery",
        BUDGET,
        |events| deleted_message(events, "41") && deleted_message(events, "42"),
        |events| {
            ["41", "42"].iter().find_map(|id| {
                let seen = deliveries(events, id);
                (seen > 13 && !deleted_message(events, id))
                    .then(|| format!("{seen} deliveries of message {id} and it is still deferred"))
            })
        },
    );
    assert!(world.gh("acquire").is_empty());
    let events = world.events();
    assert_eq!(deliveries(&events, "41"), 13);
    assert_eq!(deliveries(&events, "42"), 13);
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn a_persistent_outage_never_makes_a_message_final() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::a_persistent_outage_never_makes_a_message_final";
    let mut world = World::new("T2i", 1, true)?;
    world.script_refusals(
        &json!({"run.get": {"after_session": true, "replies": vec![json!({"status": 503}); 80]}}),
    )?;
    world.queue_message(91, &[push_offer(1, 9001, "main", WORKFLOW)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "fourteen deliveries of message 91",
        BUDGET,
        |events| deliveries(events, "91") >= 14,
        |events| {
            deleted_message(events, "91")
                .then(|| "message 91 went final although GitHub was only unavailable".to_owned())
        },
    );
    assert!(!deleted_messages(&world).contains(&"91".to_owned()));
    assert_eq!(acquire_ids(&world), Vec::<String>::new());
    assert!(
        admissions(&world)
            .iter()
            .all(|line| line == DEFERRED_UNAVAILABLE),
        "{:?}",
        admissions(&world)
    );
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}

#[test]
fn a_persistently_unreadable_run_answer_is_final_after_twelve_deliveries() -> TestResult<()> {
    if let Some(root) = super::child_root() {
        return super::child::run(&root);
    }
    let test = "deferral::a_persistently_unreadable_run_answer_is_final_after_twelve_deliveries";
    let mut world = World::new("T2j", 1, true)?;
    world.script_refusals(&unreadable_runs(80))?;
    world.queue_message(61, &[push_offer(1, 6101, "main", WORKFLOW)])?;
    world.spawn_controller(test, &FAST_REDELIVERY)?;
    world.wait_for_event_unless(
        "the delete of message 61 after its twelfth deferral",
        BUDGET,
        |events| deleted_message(events, "61"),
        |events| {
            let seen = deliveries(events, "61");
            (seen > 13 && !deleted_message(events, "61"))
                .then(|| format!("{seen} deliveries and the message is still deferred"))
        },
    );
    assert!(world.gh("acquire").is_empty());
    assert_eq!(deliveries(&world.events(), "61"), 13);
    assert_eq!(admissions(&world), deferred_then_blocked(12, 1));
    world.stop()?;
    assert_eq!(world.finish(30)?, "Ok(Shutdown)");
    assert_clean(&world, "1");
    Ok(())
}
