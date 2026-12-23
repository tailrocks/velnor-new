// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;

use velnor_ci::handoff::{JobState, Wait, judge_consumer};

use super::waiting::minutes_ago;
use super::world::{SIGNING_SEED, TestResult, public_hex, run, stderr};
use super::{Fixture, assert_untouched, fixture};

const DIVISOR: &str = "120";
const LISTING_PAST_THE_WAIT: usize = 45;

fn open_a_late_copy(f: &Fixture) -> Result<Output, Box<dyn std::error::Error>> {
    f.sealed()?;
    let copy = f
        .world
        .server
        .artifact("velnor-sources-test-a-1")
        .ok_or("no copy")?;
    f.world.server.put_artifact_from_listing(
        "velnor-sources-test-a-1",
        copy,
        LISTING_PAST_THE_WAIT,
    );
    let mut command = f.world.base(&f.a);
    command
        .env("VELNOR_CI_TIMEOUT_DIVISOR", DIVISOR)
        .args(["sources", "open", "--from"])
        .arg(f.a.dir.join("from"))
        .args(["--public-key", &public_hex(SIGNING_SEED)])
        .args(["--job-key", "test-a", "--asset", &f.asset]);
    run(&mut command)
}

#[test]
fn handoff_open_does_not_count_the_time_private_sources_waits_for_a_runner() -> TestResult {
    let f = fixture("handoff-producer-queued")?;
    f.world
        .server
        .set_job("private-sources", "queued", None, None);
    let output = open_a_late_copy(&f)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    Ok(())
}

#[test]
fn handoff_open_still_gives_up_on_a_private_sources_that_runs_and_seals_nothing() -> TestResult {
    let f = fixture("handoff-producer-silent")?;
    f.world.server.set_job(
        "private-sources",
        "in_progress",
        None,
        Some(&minutes_ago(1)),
    );
    let output = open_a_late_copy(&f)?;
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
fn handoff_a_job_waits_two_hours_or_its_longer_timeout_for_a_runner_before_it_is_lost() {
    for (timeout, waited_minutes, lost) in [
        (30, 31, false),
        (30, 119, false),
        (30, 120, true),
        (180, 179, false),
        (180, 180, true),
    ] {
        let wait = judge_consumer(&JobState::Queued, timeout, waited_minutes * 60, 0);
        assert_eq!(
            matches!(wait, Wait::Lost(_)),
            lost,
            "{timeout} {waited_minutes}"
        );
    }
}
