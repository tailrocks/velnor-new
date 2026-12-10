// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/runner.rs

use std::time::Duration;

use anyhow::Context;

use super::create::{Established, Token};
use super::{Freshness, MessageKind, Session, is_retriable, is_session_expired};
use crate::exec::JobCancel;
use crate::lifecycle::LifecycleError;
use crate::protocol::{RunnerJobRequestRef, RunnerStatus, SessionRecovery, TaskAgentMessage};

const MAX_CONSECUTIVE_POLL_ERRORS: u32 = 10;
const MAX_POLL_ERROR_DELAY: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub(in crate::lifecycle) enum Assignment {
    Job(RunnerJobRequestRef),
    Shutdown,
}

#[derive(Debug)]
pub(in crate::lifecycle) enum Polled {
    Message(Option<TaskAgentMessage>),
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lifecycle) enum Retried {
    Waited,
    Stopped,
}

fn backoff(base: Duration, streak: u32) -> Duration {
    base.saturating_mul(
        1_u32
            .checked_shl(streak.saturating_sub(1))
            .unwrap_or(u32::MAX),
    )
    .min(MAX_POLL_ERROR_DELAY)
}

impl Session {
    pub(in crate::lifecycle) async fn poll(
        &self,
        status: RunnerStatus,
        stop: &JobCancel,
    ) -> anyhow::Result<Polled> {
        loop {
            let id = self.auth().id.clone();
            let id = &id;
            let polled = tokio::select! {
                biased;
                () = stop.cancelled() => return Ok(Polled::Stopped),
                polled = self.with_fresh_token(|broker| async move {
                    broker.get_runner_message(id, status, true).await
                }) => polled,
            };
            match polled {
                Err(error)
                    if self.recovery == SessionRecovery::Recreate && is_session_expired(&error) =>
                {
                    match self.establish(Token::Held, stop).await {
                        Ok(Established::Created) => {
                            eprintln!("warning: the broker session expired, recreated it");
                            if stop.is_cancelled() {
                                return Ok(Polled::Stopped);
                            }
                        }
                        Ok(Established::Shutdown) => return Ok(Polled::Stopped),
                        Err(failure) => {
                            return Err(error.context(format!(
                                "recreate the expired broker session: {failure:#}"
                            )));
                        }
                    }
                }
                other => return self.settle(other?.message, stop).await,
            }
        }
    }

    async fn settle(
        &self,
        message: Option<TaskAgentMessage>,
        stop: &JobCancel,
    ) -> anyhow::Result<Polled> {
        match message {
            Some(message) if MessageKind::of(&message) == MessageKind::ForceTokenRefresh => {
                let refreshed = tokio::select! {
                    biased;
                    () = stop.cancelled() => return Ok(Polled::Stopped),
                    refreshed = self.refresh() => refreshed,
                };
                match refreshed {
                    Ok(()) => Ok(Polled::Message(None)),
                    Err(error) => {
                        self.auth().freshness = Freshness::Stale;
                        Err(error)
                    }
                }
            }
            message => Ok(Polled::Message(message)),
        }
    }

    pub(in crate::lifecycle) async fn wait_for_job(
        &self,
        error_delay: Duration,
        shutdown: &JobCancel,
    ) -> Result<Assignment, LifecycleError> {
        let mut streak = 0_u32;
        loop {
            let message = match self.poll(RunnerStatus::Online, shutdown).await {
                Ok(Polled::Message(message)) => message,
                Ok(Polled::Stopped) => return Ok(Assignment::Shutdown),
                Err(error) => {
                    streak += 1;
                    if retry_poll(error, streak, error_delay, shutdown).await? == Retried::Stopped {
                        return Ok(Assignment::Shutdown);
                    }
                    continue;
                }
            };
            streak = 0;
            let Some(message) = message else {
                continue;
            };
            match MessageKind::of(&message) {
                MessageKind::JobRequest => {
                    let request = serde_json::from_str(&message.body)
                        .context("parse RunnerJobRequest body")
                        .map_err(LifecycleError::Poll)?;
                    return Ok(Assignment::Job(request));
                }
                MessageKind::HostedRunnerShutdown => return Ok(Assignment::Shutdown),
                MessageKind::JobCancellation
                | MessageKind::ForceTokenRefresh
                | MessageKind::Other => {}
            }
        }
    }
}

pub(in crate::lifecycle) async fn retry_poll(
    error: anyhow::Error,
    streak: u32,
    error_delay: Duration,
    stop: &JobCancel,
) -> Result<Retried, LifecycleError> {
    tokio::select! {
        biased;
        () = stop.cancelled() => Ok(Retried::Stopped),
        waited = wait_to_retry(error, streak, error_delay) => waited.map(|()| Retried::Waited),
    }
}

async fn wait_to_retry(
    error: anyhow::Error,
    streak: u32,
    error_delay: Duration,
) -> Result<(), LifecycleError> {
    if !is_retriable(&error) || streak >= MAX_CONSECUTIVE_POLL_ERRORS {
        return Err(LifecycleError::Poll(error));
    }
    eprintln!("warning: polling the broker failed, retrying: {error:#}");
    tokio::time::sleep(backoff(error_delay, streak)).await;
    Ok(())
}
