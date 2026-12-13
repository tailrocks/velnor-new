// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::Result;
use velnor_runner::lifecycle::LifecycleOutcome;

use super::exec_support::Scratch;
use super::lifecycle_support::{CANCEL_BUDGET, Settings, fixture_job, run_in, run_until};
use super::support::mock_github::{
    Acknowledge, Behavior, MockGithub, OAuthTokens, Online, RECREATED_SESSION_ID, SESSION_ID,
    SessionCreate, SessionFault,
};

const SESSION: &str = "/broker/session";

fn assert_session_released(mock: &MockGithub) -> Result<()> {
    let deletes = mock.requests_to("DELETE", SESSION)?;
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].query("sessionId"), Some(SESSION_ID));
    assert_eq!(mock.held_sessions(), Vec::<&str>::new());
    Ok(())
}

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
    assert_session_released(&mock)?;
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
    assert!(mock.requests_to("DELETE", SESSION)?.is_empty());
    Ok(())
}

#[tokio::test]
async fn shutdown_ends_before_the_close_of_a_session_it_created_gets_an_answer() -> Result<()> {
    let behavior = Behavior {
        session: SessionCreate::Slow(Duration::from_millis(500)),
        close_delay: CANCEL_BUDGET * 4,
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
    assert_session_released(&mock)?;
    Ok(())
}

#[tokio::test]
async fn shutdown_while_idle_ends_before_the_close_gets_an_answer() -> Result<()> {
    let behavior = Behavior {
        online: Online::Idle,
        close_delay: CANCEL_BUDGET * 4,
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new().within(CANCEL_BUDGET),
        "the first poll",
        || Ok(mock.polls("Online")? >= 1),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_session_released(&mock)?;
    Ok(())
}

#[tokio::test]
async fn shutdown_during_a_close_that_began_without_it_bounds_that_close() -> Result<()> {
    let behavior = Behavior {
        acknowledge: Acknowledge::JobGone,
        close_delay: CANCEL_BUDGET * 4,
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new().within(CANCEL_BUDGET),
        "the delete session request",
        || Ok(!mock.requests_to("DELETE", SESSION)?.is_empty()),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    assert_session_released(&mock)?;
    Ok(())
}

#[tokio::test]
async fn shutdown_during_session_recreation_closes_the_recreated_session() -> Result<()> {
    let behavior = Behavior {
        online: Online::SessionExpiresOnce,
        session: SessionCreate::SlowWhenRecreated(Duration::from_millis(500)),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new().within(CANCEL_BUDGET),
        "the second create session request",
        || Ok(mock.requests_to("POST", SESSION)?.len() == 2),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    let creates = mock.requests_to("POST", SESSION)?;
    assert_eq!(creates.len(), 2);
    let deletes = mock.requests_to("DELETE", SESSION)?;
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].query("sessionId"), Some(RECREATED_SESSION_ID));
    assert_eq!(mock.held_sessions(), Vec::<&str>::new());
    Ok(())
}

#[tokio::test]
async fn shutdown_during_the_poll_error_wait_ends_before_the_error_delay() -> Result<()> {
    let behavior = Behavior {
        online: Online::Fails(503),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;

    let outcome = run_until(
        &mock,
        &scratch,
        Settings::new()
            .retrying_polls_every(Duration::from_secs(60))
            .within(CANCEL_BUDGET),
        "the first Online poll",
        || Ok(mock.polls("Online")? >= 1),
    )
    .await??;

    assert_eq!(outcome, LifecycleOutcome::NoJob);
    Ok(())
}
