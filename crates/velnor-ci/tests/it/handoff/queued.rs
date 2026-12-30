// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;

use velnor_ci::handoff::{JobState, Wait, judge_consumer};

use super::waiting::minutes_ago;
use super::world::{SIGNING_SEED, TestResult, public_hex, run, stderr};
use super::{Fixture, assert_untouched, fixture};

const DIVISOR: &str = "120";
const LISTING_PAST_THE_WAIT: usize = 45;
const CALLS_PAST_THE_WAIT: usize = 15;
const LOOKS_PAST_THE_WAIT: usize = 11;
const TRIES: usize = 3;

fn open_a_copy(f: &Fixture, from_listing: usize) -> Result<Output, Box<dyn std::error::Error>> {
    let copy = f
        .world
        .server
        .artifact("velnor-sources-test-a-1")
        .ok_or("no copy")?;
    f.world
        .server
        .put_artifact_from_listing("velnor-sources-test-a-1", copy, from_listing);
    f.world.server.set_remaining(Some(400));
    let mut command = f.world.base(&f.a);
    command
        .env("VELNOR_CI_TIMEOUT_DIVISOR", DIVISOR)
        .args(["sources", "open", "--from"])
        .arg(f.a.dir.join("from"))
        .args(["--public-key", &public_hex(SIGNING_SEED)])
        .args(["--job-key", "test-a", "--asset", &f.asset]);
    run(&mut command)
}

fn sealed_by_a_running_producer(
    name: &str,
) -> Result<(Fixture, usize), Box<dyn std::error::Error>> {
    let f = fixture(name)?;
    f.sealed()?;
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(0)),
    );
    let listings = f.world.server.count("jobs");
    Ok((f, listings))
}

fn assert_opened_after_the_start(f: &Fixture) -> TestResult {
    let lists = f.world.server.count("list");
    let output = open_a_copy(f, 2)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    assert!(
        f.world.server.count("list") - lists <= 3,
        "no artifact listing while no copy can exist"
    );
    Ok(())
}

#[test]
fn handoff_open_does_not_count_the_time_private_sources_waits_for_a_runner() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-queued")?;
    f.world
        .server
        .start_job_from_call("private-sources", before + CALLS_PAST_THE_WAIT);
    assert_opened_after_the_start(&f)
}

#[test]
fn handoff_open_does_not_count_the_time_before_private_sources_is_listed() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-unlisted")?;
    f.world
        .server
        .list_job_from_call("private-sources", before + CALLS_PAST_THE_WAIT);
    assert_opened_after_the_start(&f)
}

#[test]
fn handoff_open_outlasts_a_failed_listing_while_private_sources_is_queued() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-queued-error")?;
    f.world
        .server
        .start_job_from_call("private-sources", before + 5);
    f.world.server.fail_jobs_calls(before + 2..=before + 4);
    assert_opened_after_the_start(&f)
}

#[test]
fn handoff_open_waits_for_a_copy_after_a_long_queue() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-queued-late-copy")?;
    f.world
        .server
        .start_job_from_call("private-sources", before + CALLS_PAST_THE_WAIT);
    let output = open_a_copy(&f, 4)?;
    assert!(output.status.success(), "{}", stderr(&output));
    Ok(())
}

#[test]
fn handoff_open_waits_for_a_producer_that_started_long_before_it() -> TestResult {
    let f = fixture("handoff-producer-early")?;
    f.sealed()?;
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(60)),
    );
    let output = open_a_copy(&f, 5)?;
    assert!(output.status.success(), "{}", stderr(&output));
    Ok(())
}

#[test]
fn handoff_open_outlasts_a_failed_first_listing_of_the_jobs() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-first-listing-error")?;
    f.world.server.fail_jobs_calls(before + 1..=before + TRIES);
    f.world
        .server
        .start_job_from_call("private-sources", before + TRIES + 3);
    let output = open_a_copy(&f, 6)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.world.server.count("jobs") >= before + TRIES + 3);
    Ok(())
}

#[test]
fn handoff_open_names_the_listing_error_when_the_jobs_never_show() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-jobs-never-listed")?;
    f.world.server.fail_jobs_from_call(before + 1);
    let output = open_a_copy(&f, LISTING_PAST_THE_WAIT)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("cannot list the jobs: failed after 3 attempts"),
        "{}",
        stderr(&output)
    );
    assert!(f.world.server.count("jobs") > before + TRIES);
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_open_names_the_way_out_when_only_later_listings_fail() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-jobs-listed-once")?;
    f.world.server.fail_jobs_from_call(before + 2);
    let output = open_a_copy(&f, LISTING_PAST_THE_WAIT)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("private-sources must run again"),
        "{}",
        stderr(&output)
    );
    assert!(f.world.server.count("jobs") > before + TRIES);
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_open_still_gives_up_on_a_private_sources_that_runs_and_seals_nothing() -> TestResult {
    let f = fixture("handoff-producer-silent")?;
    f.sealed()?;
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(1)),
    );
    let output = open_a_copy(&f, LISTING_PAST_THE_WAIT)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("private-sources must run again"),
        "{}",
        stderr(&output)
    );
    assert!(f.world.server.count("list") < LISTING_PAST_THE_WAIT);
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_open_looks_for_a_copy_once_more_after_an_outage_longer_than_the_wait() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-queued-outage")?;
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(20)),
    );
    f.world
        .server
        .start_job_from_call("private-sources", before + 2);
    f.world
        .server
        .fail_jobs_calls(before + 2..=before + 1 + LOOKS_PAST_THE_WAIT * TRIES);
    assert_opened_after_the_start(&f)
}

#[test]
fn handoff_open_gives_up_when_a_queued_private_sources_starts_and_seals_nothing() -> TestResult {
    let (f, before) = sealed_by_a_running_producer("handoff-producer-queued-silent")?;
    f.world
        .server
        .start_job_from_call("private-sources", before + 3);
    let output = open_a_copy(&f, LISTING_PAST_THE_WAIT)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("private-sources must run again"),
        "{}",
        stderr(&output)
    );
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_a_job_waits_two_hours_or_its_longer_timeout_for_a_runner_before_it_is_lost() {
    for (timeout, queue_minimum, waited_minutes, lost) in [
        (30, 120, 31, false),
        (30, 120, 119, false),
        (30, 120, 120, true),
        (30, 0, 29, false),
        (30, 0, 31, true),
        (30, 0, 119, true),
        (180, 120, 179, false),
        (180, 120, 180, true),
        (180, 0, 179, false),
        (180, 0, 180, true),
    ] {
        let wait = judge_consumer(
            &JobState::Queued,
            timeout,
            waited_minutes * 60,
            0,
            queue_minimum,
        );
        assert_eq!(
            matches!(wait, Wait::Lost(_)),
            lost,
            "{timeout} {queue_minimum} {waited_minutes}"
        );
    }
}
