// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{SystemTime, UNIX_EPOCH};

use velnor_ci::handoff::rfc3339_utc;

use super::world::{TestResult, World, run, stderr};
use super::{assert_untouched, fixture};

fn minutes_ago(minutes: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0));
    rfc3339_utc(now - minutes * 60)
}

#[test]
fn handoff_a_missing_key_at_the_deadline_fails_only_that_jobs_copy() -> TestResult {
    let f = fixture("handoff-missing-key")?;
    f.world
        .server
        .set_job("test-b", "in_progress", None, Some(&minutes_ago(20)));
    let output = f.world.seal(
        &f.sealer,
        &["test-a=30", "test-b=30"],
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
        &["test-a=30", "test-b=360"],
        &["--asset", &f.asset],
    )?;
    assert!(!output.status.success());
    assert!(stderr(&output).contains("skipped"), "{}", stderr(&output));
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_completed_job_gets_one_more_listing_before_it_is_given_up() -> TestResult {
    let f = fixture("handoff-relist")?;
    let name = "velnor-key-test-a-1";
    let key = f.world.server.artifact(name).ok_or("no key")?;
    f.world.server.put_artifact_after(name, key, 2);
    f.world
        .server
        .set_job("test-a", "completed", Some("success"), None);
    let output = f
        .world
        .seal(&f.sealer, &["test-a=30"], &["--asset", &f.asset])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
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
    assert_untouched(&f.a);
    Ok(())
}

fn budget(
    world: &World,
    remaining: u64,
    expect: &[&str],
) -> Result<std::process::Output, Box<dyn std::error::Error>> {
    world.server.set_remaining(remaining);
    let sealer = world.job("budget")?;
    let mut command = world.base(&sealer);
    command.args(["sources", "budget"]);
    for expectation in expect {
        command.args(["--expect", expectation]);
    }
    run(&mut command)
}

#[test]
fn handoff_a_budget_too_low_for_the_expected_jobs_is_refused_and_a_long_timeout_is_clamped()
-> TestResult {
    let world = World::new("handoff-budget");
    let low = budget(&world, 100, &["test-a=30", "test-b=30"])?;
    assert!(!low.status.success());
    assert!(
        stderr(&low).contains("100 requests remain"),
        "{}",
        stderr(&low)
    );
    let clamped = budget(&world, 200, &["test-a=360"])?;
    assert!(clamped.status.success(), "{}", stderr(&clamped));
    Ok(())
}
