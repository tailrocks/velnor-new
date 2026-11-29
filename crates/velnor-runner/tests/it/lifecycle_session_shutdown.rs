// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::Result;
use velnor_runner::lifecycle::LifecycleOutcome;

use super::exec_support::Scratch;
use super::lifecycle_support::{CANCEL_BUDGET, Settings, fixture_job, run_in, run_until};
use super::support::mock_github::{Behavior, MockGithub, OAuthTokens, SessionCreate, SessionFault};

const SESSION: &str = "/broker/session";

#[tokio::test]
async fn shutdown_during_session_creation_closes_the_created_session() -> Result<()> {
    let behavior = Behavior {
        session: SessionCreate::Slow(Duration::from_millis(500)),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new().within(CANCEL_BUDGET),
        "the create session request",
        || Ok(!mock.requests_to("POST", SESSION)?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_eq!(mock.requests_to("POST", SESSION)?.len(), 1);
    assert_eq!(mock.requests_to("DELETE", SESSION)?.len(), 1);
    assert!(mock.requests_to("POST", "/run/acquirejob")?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_before_the_create_request_sends_nothing() -> Result<()> {
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let settings = Settings::new().within(CANCEL_BUDGET);
    settings.shutdown.cancel();

    let outcome = run_in(&mock, &scratch, settings).await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(mock.requests_to("POST", "/oauth/token")?.is_empty());
    assert!(mock.requests_to("POST", SESSION)?.is_empty());
    assert!(mock.requests_to("DELETE", SESSION)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_during_the_sign_in_before_session_creation_sends_no_session_request() -> Result<()>
{
    let behavior = Behavior {
        oauth: OAuthTokens::Slow(Duration::from_secs(30)),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new().within(CANCEL_BUDGET),
        "the sign in request",
        || Ok(!mock.requests_to("POST", "/oauth/token")?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert!(mock.requests_to("POST", SESSION)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_during_the_retry_wait_ends_before_the_retry_interval() -> Result<()> {
    let behavior = Behavior {
        session: SessionCreate::failing(SessionFault::Unavailable, 100),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;
    let settings = Settings::new()
        .retrying_sessions_every(CANCEL_BUDGET * 4)
        .within(CANCEL_BUDGET);

    let outcome = run_until(
        &mock,
        &scratch,
        settings,
        "the create session request",
        || Ok(!mock.requests_to("POST", SESSION)?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_eq!(mock.requests_to("POST", SESSION)?.len(), 1);
    assert!(mock.requests_to("DELETE", SESSION)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_abandons_a_create_that_outlasts_the_grace() -> Result<()> {
    let behavior = Behavior {
        session: SessionCreate::Slow(CANCEL_BUDGET * 4),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;
    let settings = Settings::new()
        .abandoning_a_session_create_after(Duration::from_millis(200))
        .within(CANCEL_BUDGET);

    let outcome = run_until(
        &mock,
        &scratch,
        settings,
        "the create session request",
        || Ok(!mock.requests_to("POST", SESSION)?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_eq!(mock.requests_to("POST", SESSION)?.len(), 1);
    assert!(mock.requests_to("DELETE", SESSION)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_ends_before_the_close_of_a_session_it_created_gets_an_answer() -> Result<()> {
    let bound = Duration::from_millis(300);
    let behavior = Behavior {
        session: SessionCreate::Slow(Duration::from_millis(500)),
        close_delay: CANCEL_BUDGET * 4,
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;
    let settings = Settings::new()
        .closing_a_session_created_during_shutdown_within(bound)
        .within(CANCEL_BUDGET);
    let started = std::time::Instant::now();

    let outcome = run_until(
        &mock,
        &scratch,
        settings,
        "the create session request",
        || Ok(!mock.requests_to("POST", SESSION)?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_eq!(mock.requests_to("DELETE", SESSION)?.len(), 1);
    assert!(
        started.elapsed() < CANCEL_BUDGET / 3,
        "the close that never answered was bounded by {bound:?}: {:?}",
        started.elapsed()
    );
    Ok(())
}
