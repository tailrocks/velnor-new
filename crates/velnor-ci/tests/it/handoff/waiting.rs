// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{SystemTime, UNIX_EPOCH};

use velnor_ci::handoff::rfc3339_utc;
use velnor_ci::handoff_recipients::encode_public;

use super::world::{SIGNING_SEED, TestResult, World, public_hex, recipients, run, stderr};
use super::{assert_untouched, fixture};

pub(super) fn minutes_ago(minutes: i64) -> String {
    seconds_ago(minutes * 60)
}

pub(super) fn seconds_ago(seconds: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    rfc3339_utc(now - seconds)
}

#[test]
fn handoff_a_missing_key_at_the_deadline_fails_only_that_jobs_copy() -> TestResult {
    let f = fixture("handoff-missing-key")?;
    f.world
        .server
        .set_job("test-b", "in_progress", None, Some(&minutes_ago(20)));
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[
            ("test-a", "test-a", 30, &[0]),
            ("test-b", "test-b", 30, &[]),
        ]),
        &["--asset", &f.asset],
    )?;
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("test-b") && !message.contains("test-a:"),
        "{message}"
    );
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    assert!(!f.world.server.has_artifact("velnor-sources-test-b-1"));
    Ok(())
}

#[test]
fn handoff_a_skipped_job_stops_being_waited_for() -> TestResult {
    let f = fixture("handoff-skipped")?;
    f.world
        .server
        .set_job("test-b", "completed", Some("skipped"), None);
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[
            ("test-a", "test-a", 30, &[0]),
            ("test-b", "test-b", 360, &[]),
        ]),
        &["--asset", &f.asset],
    )?;
    assert!(!output.status.success());
    assert!(stderr(&output).contains("skipped"), "{}", stderr(&output));
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_completed_job_gets_one_more_jobs_listing_and_no_copy_when_it_shows_a_key() -> TestResult
{
    let f = fixture("handoff-relist")?;
    let key = encode_public(&f.public);
    f.world
        .server
        .set_job("test-a", "completed", Some("success"), None);
    f.world
        .server
        .set_steps("test-a", &[&format!("velnor-key {key}")], 2);
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[("test-a", "test-a", 30, &[0])]),
        &["--asset", &f.asset, "--queue-wait-minutes", "120"],
    )?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(f.world.server.count("jobs"), 2);
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_open_stops_waiting_when_private_sources_failed() -> TestResult {
    let f = fixture("handoff-producer-failed")?;
    f.world
        .server
        .set_job("private-sources", "completed", Some("failure"), None);
    let output = f.open_a()?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("private-sources ended with failure"),
        "{}",
        stderr(&output)
    );
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_a_rerun_of_failed_jobs_says_to_rerun_all_jobs() -> TestResult {
    for (conclusion, attempt, advised) in [
        ("success", "2", true),
        ("success", "1", false),
        ("failure", "2", false),
    ] {
        let f = fixture(&format!("handoff-rerun-{conclusion}-{attempt}"))?;
        if attempt == "2" {
            f.world.server.rerun(&[], &minutes_ago(5));
        }
        f.world
            .server
            .set_job("private-sources", "completed", Some(conclusion), None);
        let mut command = f.world.base(&f.a);
        command
            .env("GITHUB_RUN_ATTEMPT", attempt)
            .args(["sources", "open", "--from"])
            .arg(f.a.dir.join("from"))
            .args(["--public-key", &public_hex(SIGNING_SEED)])
            .args(["--job-key", "test-a", "--asset", &f.asset]);
        let output = run(&mut command)?;
        assert!(!output.status.success());
        let message = stderr(&output);
        assert!(
            message.contains(&format!("private-sources ended with {conclusion}")),
            "{message}"
        );
        assert_eq!(message.contains("re-run all jobs"), advised, "{message}");
    }
    Ok(())
}

#[test]
fn handoff_open_checks_the_producer_only_on_the_rounds_the_budget_prices() -> TestResult {
    let f = fixture("handoff-open-cadence")?;
    f.sealed()?;
    let copy = f
        .world
        .server
        .artifact("velnor-sources-test-a-1")
        .ok_or("no copy")?;
    f.world
        .server
        .put_artifact_from_listing("velnor-sources-test-a-1", copy, 3);
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(1)),
    );
    let (lists, jobs) = (f.world.server.count("list"), f.world.server.count("jobs"));
    let output = f.open_a()?;
    assert!(output.status.success(), "{}", stderr(&output));
    let polls = f.world.server.count("list") - lists;
    let checks = (0..u32::try_from(polls)?)
        .filter(|round| velnor_ci::handoff::producer_due(*round))
        .count();
    assert_eq!(polls, 3, "the copy shows on the third listing");
    assert_eq!(f.world.server.count("jobs") - jobs, checks);
    assert_eq!(checks, 1);
    Ok(())
}

#[test]
fn handoff_a_jobs_listing_error_fails_only_the_recipients_still_pending() -> TestResult {
    let f = fixture("handoff-jobs-error")?;
    f.world
        .server
        .set_job("test-b", "in_progress", None, Some(&minutes_ago(1)));
    f.world.server.fail_jobs_from_call(2);
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[
            ("test-a", "test-a", 30, &[0]),
            ("test-b", "test-b", 30, &[]),
        ]),
        &["--asset", &f.asset],
    )?;
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("sealed 1 of 2 copies"), "{message}");
    assert!(
        message.contains("test-b:") && !message.contains("test-a:"),
        "{message}"
    );
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

fn budget(
    world: &World,
    remaining: u64,
    entries: &[(&str, &str, u32, &[usize])],
    hold_minutes: &str,
    queue_wait_minutes: Option<&str>,
) -> Result<std::process::Output, Box<dyn std::error::Error>> {
    world.server.set_remaining(Some(remaining));
    let sealer = world.job("budget")?;
    let mut command = world.base(&sealer);
    command
        .env("VELNOR_SOURCES_RECIPIENTS", recipients(entries))
        .args([
            "sources",
            "budget",
            "--recipients-env",
            "VELNOR_SOURCES_RECIPIENTS",
            "--hold-minutes",
            hold_minutes,
        ]);
    if let Some(minutes) = queue_wait_minutes {
        command.args(["--queue-wait-minutes", minutes]);
    }
    run(&mut command)
}

#[test]
fn handoff_a_budget_too_low_for_the_expected_jobs_is_refused_and_a_long_timeout_is_clamped()
-> TestResult {
    let world = World::new("handoff-budget");
    let low = budget(
        &world,
        100,
        &[("test-a", "test-a", 30, &[]), ("test-b", "test-b", 30, &[])],
        "0",
        Some("120"),
    )?;
    assert!(!low.status.success());
    assert!(
        stderr(&low).contains("100 requests remain"),
        "{}",
        stderr(&low)
    );
    let clamped = budget(
        &world,
        280,
        &[("test-a", "test-a", 360, &[])],
        "0",
        Some("120"),
    )?;
    assert!(clamped.status.success(), "{}", stderr(&clamped));
    Ok(())
}

#[test]
fn handoff_the_budget_only_warns_when_the_remaining_requests_do_not_cover_the_hold() -> TestResult {
    let world = World::new("handoff-budget-hold");
    let jobs: &[(&str, &str, u32, &[usize])] = &[("test-a", "test-a", 30, &[])];
    for (remaining, hold_minutes, warns) in
        [(271, "0", false), (271, "30", true), (285, "30", false)]
    {
        let output = budget(&world, remaining, jobs, hold_minutes, Some("120"))?;
        assert!(output.status.success(), "{}", stderr(&output));
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert_eq!(text.starts_with("::warning::"), warns, "{text}");
    }
    let too_low = budget(&world, 100, jobs, "30", Some("120"))?;
    assert!(!too_low.status.success());
    Ok(())
}

#[test]
fn handoff_a_budget_that_does_not_cover_queued_job_listings_is_refused() -> TestResult {
    let world = World::new("handoff-budget-queued");
    let names: Vec<String> = (0..9).map(|index| format!("test-{index}")).collect();
    let empty: &[usize] = &[];
    let entries: Vec<(&str, &str, u32, &[usize])> = names
        .iter()
        .map(|name| (name.as_str(), name.as_str(), 30, empty))
        .collect();
    let eight = budget(&world, 1000, &entries[..8], "0", Some("120"))?;
    assert!(eight.status.success(), "{}", stderr(&eight));
    let nine = budget(&world, 1000, &entries, "0", Some("120"))?;
    assert!(!nine.status.success());
    let message = stderr(&nine);
    assert!(message.contains("1079"), "{message}");
    Ok(())
}

#[test]
fn handoff_a_budget_without_a_queue_floor_prices_only_the_recipient_timeout() -> TestResult {
    let world = World::new("handoff-budget-no-queue-floor");
    let names: Vec<String> = (0..8).map(|index| format!("test-{index}")).collect();
    let empty: &[usize] = &[];
    let entries: Vec<(&str, &str, u32, &[usize])> = names
        .iter()
        .map(|name| (name.as_str(), name.as_str(), 30, empty))
        .collect();
    let refused = budget(&world, 950, &entries, "0", Some("120"))?;
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(message.contains("978"), "{message}");
    let accepted = budget(&world, 950, &entries, "0", None)?;
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    let text = String::from_utf8_lossy(&accepted.stdout);
    assert!(text.contains("938"), "{text}");
    Ok(())
}

#[test]
fn handoff_a_queue_wait_above_the_recipient_timeout_bound_is_refused() -> TestResult {
    let world = World::new("handoff-queue-wait-bound");
    let jobs: &[(&str, &str, u32, &[usize])] = &[("test-a", "test-a", 30, &[])];
    let accepted = budget(&world, 300, jobs, "0", Some("10080"))?;
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    let refused = budget(&world, 300, jobs, "0", Some("10081"))?;
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(
        message.contains("--queue-wait-minutes") && message.contains("10080"),
        "{message}"
    );

    let f = fixture("handoff-seal-queue-wait-bound")?;
    let key = encode_public(&f.public);
    f.world
        .server
        .set_job("test-a", "completed", Some("success"), None);
    f.world
        .server
        .set_steps("test-a", &[&format!("velnor-key {key}")], 2);
    let entries = recipients(&[("test-a", "test-a", 30, &[0])]);
    let accepted = f.world.seal(
        &f.sealer,
        &entries,
        &["--asset", &f.asset, "--queue-wait-minutes", "10080"],
    )?;
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    let refused = f.world.seal(
        &f.sealer,
        &entries,
        &["--asset", &f.asset, "--queue-wait-minutes", "10081"],
    )?;
    assert!(!refused.status.success());
    let message = stderr(&refused);
    assert!(
        message.contains("--queue-wait-minutes") && message.contains("10080"),
        "{message}"
    );
    Ok(())
}
