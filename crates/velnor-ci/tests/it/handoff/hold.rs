// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::process::Output;
use std::time::{Duration, Instant};

use super::waiting::{minutes_ago, seconds_ago};
use super::world::{TestResult, World, recipients, run, stderr};

const FAST_POLLS: &str = "30";

pub(super) fn hold(
    world: &World,
    recipients: &str,
    minutes: &str,
) -> Result<Output, Box<dyn Error>> {
    hold_until(world, recipients, [minutes, "0"], FAST_POLLS, None)
}

fn hold_with_queue(
    world: &World,
    recipients: &str,
    minutes: &str,
) -> Result<Output, Box<dyn Error>> {
    hold_until(world, recipients, [minutes, "0"], FAST_POLLS, Some("120"))
}

fn hold_until(
    world: &World,
    recipients: &str,
    [minutes, until_job_minute]: [&str; 2],
    divisor: &str,
    queue_wait: Option<&str>,
) -> Result<Output, Box<dyn Error>> {
    let job = world.job("holder")?;
    let mut command = world.base(&job);
    command
        .env("ACTIONS_RUNTIME_TOKEN", "")
        .env("VELNOR_CI_TIMEOUT_DIVISOR", divisor)
        .env("VELNOR_SOURCES_RECIPIENTS", recipients)
        .args(["sources", "hold", "--recipients-env"])
        .args(["VELNOR_SOURCES_RECIPIENTS", "--minutes", minutes])
        .args(["--until-job-minute", until_job_minute]);
    if let Some(minutes) = queue_wait {
        command.args(["--queue-wait-minutes", minutes]);
    }
    run(&mut command)
}

fn two() -> String {
    recipients(&[("a", "Test A", 30, &[]), ("b", "Test B", 30, &[])])
}

fn ended(world: &World, name: &str, conclusion: Option<&str>) {
    world.server.set_job(name, "completed", conclusion, None);
}

#[test]
fn handoff_hold_ends_green_when_every_recipient_ended_without_a_failure() -> TestResult {
    let world = World::new("handoff-hold-green");
    for conclusion in ["success", "skipped", "neutral"] {
        ended(&world, "Test A", Some("success"));
        ended(&world, "Test B", Some(conclusion));
        ended(&world, "Another job", Some("failure"));
        let output = if conclusion == "success" {
            hold_with_queue(&world, &two(), "5")?
        } else {
            hold(&world, &two(), "5")?
        };
        assert!(output.status.success(), "{conclusion}: {}", stderr(&output));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("::warning"));
    }
    Ok(())
}

#[test]
fn handoff_hold_fails_at_once_on_any_other_conclusion() -> TestResult {
    let world = World::new("handoff-hold-red");
    world
        .server
        .set_job("Test A", "in_progress", None, Some("2026-01-01T00:00:00Z"));
    for conclusion in [
        Some("failure"),
        Some("cancelled"),
        Some("timed_out"),
        Some("action_required"),
        None,
    ] {
        ended(&world, "Test B", conclusion);
        let before = world.server.count("jobs");
        let output = hold(&world, &two(), "5")?;
        assert_eq!(output.status.code(), Some(1), "{conclusion:?}");
        let message = stderr(&output);
        assert!(
            message.contains("Test B") && !message.contains("Test A"),
            "{message}"
        );
        let listings = if conclusion.is_none() { 2 } else { 1 };
        assert_eq!(
            world.server.count("jobs") - before,
            listings,
            "{conclusion:?}"
        );
    }
    Ok(())
}

#[test]
fn handoff_hold_lists_once_more_before_it_fails_on_a_missing_conclusion() -> TestResult {
    let world = World::new("handoff-hold-late-conclusion");
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("success"));
    world.server.conclude_job_from_call("Test B", 2);
    let output = hold(&world, &two(), "5")?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(world.server.count("jobs"), 2);
    Ok(())
}

#[test]
fn handoff_hold_waits_for_a_recipient_that_is_not_listed_yet() -> TestResult {
    let world = World::new("handoff-hold-unlisted");
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("failure"));
    world.server.list_job_from_call("Test B", 3);
    let output = hold(&world, &two(), "5")?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(world.server.count("jobs") >= 3);
    Ok(())
}

#[test]
fn handoff_hold_outlasts_an_api_error_and_still_sees_the_failure() -> TestResult {
    let world = World::new("handoff-hold-api-error");
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("failure"));
    world.server.fail_jobs_calls(1..=2);
    let output = hold(&world, &two(), "5")?;
    assert_eq!(output.status.code(), Some(1));
    let message = stderr(&output);
    assert!(message.contains("Test B ended with failure"), "{message}");
    Ok(())
}

#[test]
fn handoff_hold_at_its_limit_warns_with_the_unfinished_jobs_and_ends_green() -> TestResult {
    let world = World::new("handoff-hold-limit");
    ended(&world, "Test A", Some("success"));
    world
        .server
        .set_job("Test B", "in_progress", None, Some("2026-01-01T00:00:00Z"));
    let output = hold(&world, &two(), "0")?;
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.starts_with("::warning::"), "{text}");
    assert!(
        text.contains("Test B") && !text.contains("Test A"),
        "{text}"
    );
    Ok(())
}

#[test]
fn handoff_hold_with_no_selected_recipient_ends_green_without_a_request() -> TestResult {
    let world = World::new("handoff-hold-empty");
    let output = hold(&world, "[]", "5")?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(world.server.count("jobs"), 0);
    Ok(())
}

#[test]
fn handoff_hold_after_a_short_seal_waits_until_the_given_minute_of_its_job() -> TestResult {
    for (started, code, listings) in [(5, 1, 3), (90, 0, 1)] {
        let world = World::new(&format!("handoff-hold-job-minute-{started}"));
        world.server.set_job(
            "private-sources",
            "in_progress",
            None,
            Some(&minutes_ago(started)),
        );
        ended(&world, "Test A", Some("success"));
        ended(&world, "Test B", Some("failure"));
        world.server.list_job_from_call("Test B", 3);
        let output = hold_until(&world, &two(), ["0", "60"], FAST_POLLS, None)?;
        assert_eq!(output.status.code(), Some(code), "{}", stderr(&output));
        assert_eq!(world.server.count("jobs"), listings, "{started}");
    }
    Ok(())
}

#[test]
fn handoff_hold_slows_down_when_few_requests_remain() -> TestResult {
    let world = World::new("handoff-hold-low-budget");
    world.server.set_remaining(Some(100));
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("success"));
    world.server.list_job_from_call("Test B", 2);
    let started = Instant::now();
    let output = hold_until(&world, &two(), ["5", "0"], "60", None)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(started.elapsed() >= Duration::from_secs(4));
    Ok(())
}

#[test]
fn handoff_a_running_hold_ends_when_the_given_minute_of_its_job_arrives() -> TestResult {
    let world = World::new("handoff-hold-minute-arrives");
    world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&seconds_ago(60 * 60 - 3)),
    );
    ended(&world, "Test A", Some("success"));
    world
        .server
        .set_job("Test B", "in_progress", None, Some(&minutes_ago(5)));
    let output = hold_until(&world, &two(), ["0", "60"], FAST_POLLS, None)?;
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.starts_with("::warning::") && text.contains("Test B"),
        "{text}"
    );
    Ok(())
}

#[test]
fn handoff_hold_goes_on_when_the_remaining_requests_are_unknown() -> TestResult {
    let world = World::new("handoff-hold-unknown-budget");
    world.server.set_remaining(None);
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("failure"));
    world.server.list_job_from_call("Test B", 2);
    let output = hold(&world, &two(), "5")?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(message.contains("Test B ended with failure"), "{message}");
    Ok(())
}

#[test]
fn handoff_hold_with_only_a_minute_of_its_job_outlasts_a_failed_first_listing() -> TestResult {
    let world = World::new("handoff-hold-first-listing");
    world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(5)),
    );
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("failure"));
    world.server.fail_jobs_calls(1..=1);
    let output = hold_until(&world, &two(), ["0", "60"], FAST_POLLS, None)?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    Ok(())
}

#[test]
fn handoff_hold_ignores_recipient_jobs_carried_over_from_an_earlier_attempt() -> TestResult {
    let world = World::new("handoff-hold-carried-over");
    world.server.rerun(&[], &minutes_ago(5));
    world.server.set_job(
        "Test A",
        "completed",
        Some("success"),
        Some(&minutes_ago(1)),
    );
    world.server.set_job(
        "Test B",
        "completed",
        Some("failure"),
        Some(&minutes_ago(10)),
    );
    let before = world.server.count("jobs");
    let output = hold(&world, &two(), "5")?;
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.contains("Every job that got a copy has ended without a failure"),
        "{text}"
    );
    assert!(!text.contains("::warning"), "{text}");
    assert_eq!(world.server.count("jobs") - before, 1);
    assert_eq!(world.server.count("attempt"), 1);
    Ok(())
}

#[test]
fn handoff_hold_still_fails_on_a_current_attempt_failure_beside_a_carried_over_one() -> TestResult {
    let world = World::new("handoff-hold-current-failure");
    world.server.rerun(&[], &minutes_ago(5));
    world.server.set_job(
        "Test A",
        "completed",
        Some("failure"),
        Some(&minutes_ago(1)),
    );
    world.server.set_job(
        "Test B",
        "completed",
        Some("failure"),
        Some(&minutes_ago(10)),
    );
    let output = hold(&world, &two(), "5")?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(message.contains("Test A"), "{message}");
    assert!(!message.contains("Test B"), "{message}");
    Ok(())
}

#[test]
fn handoff_hold_treats_no_attempt_metadata_as_no_carried_over_jobs() -> TestResult {
    let world = World::new("handoff-hold-no-metadata");
    world.server.rerun(&[], "");
    world.server.set_job(
        "Test A",
        "completed",
        Some("success"),
        Some(&minutes_ago(1)),
    );
    world.server.set_job(
        "Test B",
        "completed",
        Some("failure"),
        Some(&minutes_ago(10)),
    );
    let output = hold(&world, &two(), "5")?;
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(message.contains("Test B"), "{message}");
    assert_eq!(world.server.count("attempt"), 1);
    Ok(())
}

#[test]
fn handoff_hold_reads_attempt_metadata_only_above_attempt_one() -> TestResult {
    let world = World::new("handoff-hold-attempt-one");
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("success"));
    let output = hold(&world, &two(), "5")?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(world.server.count("attempt"), 0);
    Ok(())
}

#[test]
fn handoff_hold_refuses_a_queue_wait_above_the_recipient_timeout_bound() -> TestResult {
    let world = World::new("handoff-hold-queue-wait-bound");
    ended(&world, "Test A", Some("success"));
    ended(&world, "Test B", Some("success"));
    let accepted = hold_until(&world, &two(), ["5", "0"], FAST_POLLS, Some("10080"))?;
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    let refused = hold_until(&world, &two(), ["5", "0"], FAST_POLLS, Some("10081"))?;
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(
        message.contains("--queue-wait-minutes") && message.contains("10080"),
        "{message}"
    );
    Ok(())
}
