// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/runner.rs

mod create;
mod credentials;
mod poll;
mod timeouts;

use std::future::Future;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use anyhow::anyhow;

use super::LifecycleError;
use crate::context_value::ordinal_ignore_case_eq;
use crate::exec::JobCancel;
use crate::protocol::{
    Acknowledgement, BrokerClient, BrokerErrorCategory, DecodedJitConfig, GitHubApiError,
    OAuthClient, OAuthErrorKind, OAuthJwtCredentials, RUNNER_JOB_REQUEST, RunnerOs, RunnerStatus,
    SessionRecovery, TaskAgentMessage, TaskAgentSession, TokenBackoff, broker_error_category,
    oauth_error_kind,
};
use crate::secret::Secret;
use create::{Established, Token};
use credentials::oauth_credentials;
pub(super) use poll::{Assignment, Polled, Retried, retry_poll};
pub use timeouts::SessionTimeouts;

const SESSION_CONFLICT_ATTEMPTS: u32 = 8;
const CLOCK_SKEW_ATTEMPTS: u32 = 60;
const JOB_CANCELLATION: &str = "JobCancellation";
const HOSTED_RUNNER_SHUTDOWN: &str = "HostedRunnerShutdown";
const FORCE_TOKEN_REFRESH: &str = "ForceTokenRefresh";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageKind {
    JobRequest,
    JobCancellation,
    HostedRunnerShutdown,
    ForceTokenRefresh,
    Other,
}

impl MessageKind {
    pub(super) fn of(message: &TaskAgentMessage) -> Self {
        [
            (RUNNER_JOB_REQUEST, Self::JobRequest),
            (JOB_CANCELLATION, Self::JobCancellation),
            (HOSTED_RUNNER_SHUTDOWN, Self::HostedRunnerShutdown),
            (FORCE_TOKEN_REFRESH, Self::ForceTokenRefresh),
        ]
        .into_iter()
        .find(|(name, _)| ordinal_ignore_case_eq(&message.message_type, name))
        .map_or(Self::Other, |(_, kind)| kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freshness {
    Valid,
    Stale,
}

#[derive(Debug, Clone)]
struct Auth {
    token: Secret<String>,
    freshness: Freshness,
    broker: BrokerClient,
    id: String,
}

#[derive(Debug)]
pub(super) struct Session {
    oauth: OAuthClient,
    credentials: OAuthJwtCredentials,
    base_url: String,
    os: RunnerOs,
    template: TaskAgentSession,
    retry_interval: Duration,
    timeouts: SessionTimeouts,
    shutdown: JobCancel,
    recovery: SessionRecovery,
    auth: Mutex<Auth>,
}

#[derive(Debug)]
pub(super) enum Opened {
    Session(Box<Session>),
    Shutdown,
}

fn api_status(error: &anyhow::Error) -> Option<u16> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<GitHubApiError>())
        .map(|api| api.status)
}

fn is_auth_failure(error: &anyhow::Error) -> bool {
    api_status(error) == Some(401)
}

fn refused(mut error: anyhow::Error) -> anyhow::Error {
    if let Some(api) = error.downcast_mut::<GitHubApiError>()
        && api.status == 401
    {
        api.category.get_or_insert(BrokerErrorCategory::Terminal);
    }
    error
}

fn is_retriable(error: &anyhow::Error) -> bool {
    !matches!(
        oauth_error_kind(error),
        Some(OAuthErrorKind::Refused | OAuthErrorKind::RegistrationDeleted)
    ) && !matches!(
        broker_error_category(error),
        Some(BrokerErrorCategory::Terminal | BrokerErrorCategory::Expired)
    )
}

fn is_session_expired(error: &anyhow::Error) -> bool {
    broker_error_category(error) == Some(BrokerErrorCategory::Expired)
}

fn session_id(created: TaskAgentSession) -> anyhow::Result<String> {
    created
        .session_id
        .filter(|id| !id.is_empty())
        .ok_or_else(|| anyhow!("broker session has no sessionId"))
}

impl Session {
    pub(super) async fn open(
        config: &DecodedJitConfig,
        os: RunnerOs,
        retry_interval: Duration,
        token_backoff: TokenBackoff,
        shutdown: &JobCancel,
        timeouts: SessionTimeouts,
    ) -> Result<Opened, LifecycleError> {
        let credentials = oauth_credentials(config).map_err(LifecycleError::Config)?;
        let base_url = config
            .settings
            .server_url_v2
            .clone()
            .filter(|url| !url.is_empty())
            .ok_or_else(|| LifecycleError::Config(anyhow!("JIT settings have no ServerUrlV2")))?;
        let agent_id = config
            .settings
            .agent_id
            .ok_or_else(|| LifecycleError::Config(anyhow!("JIT settings have no AgentId")))?;
        let agent_name = config.settings.agent_name.clone().unwrap_or_default();
        let oauth = OAuthClient::new(token_backoff);
        let broker =
            BrokerClient::new(&base_url, os, String::new()).map_err(LifecycleError::Session)?;
        let owner = format!("{agent_name} (PID: {})", std::process::id());
        let template = TaskAgentSession::new(owner, agent_id, agent_name);
        let session = Self {
            oauth,
            credentials,
            base_url,
            os,
            template,
            retry_interval,
            timeouts,
            shutdown: shutdown.clone(),
            recovery: config.settings.session_recovery,
            auth: Mutex::new(Auth {
                token: Secret::new(String::new()),
                freshness: Freshness::Valid,
                broker,
                id: String::new(),
            }),
        };
        let established = session
            .establish(Token::Missing, shutdown)
            .await
            .map_err(|error| match oauth_error_kind(&error) {
                Some(_) => LifecycleError::SignIn(error),
                None => LifecycleError::Session(error),
            })?;
        match established {
            Established::Shutdown => Ok(Opened::Shutdown),
            Established::Created if shutdown.is_cancelled() => {
                session.close().await;
                Ok(Opened::Shutdown)
            }
            Established::Created => Ok(Opened::Session(Box::new(session))),
        }
    }

    fn auth(&self) -> MutexGuard<'_, Auth> {
        self.auth
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn access_token(&self) -> String {
        self.auth().token.expose().clone()
    }

    pub(super) async fn fresh_access_token(&self) -> anyhow::Result<String> {
        self.refresh().await?;
        Ok(self.access_token())
    }

    async fn refresh(&self) -> anyhow::Result<()> {
        let token = self
            .oauth
            .exchange_client_credentials(&self.credentials)
            .await?
            .token;
        let broker = BrokerClient::new(&self.base_url, self.os, token.clone())?;
        let mut auth = self.auth();
        auth.token = Secret::new(token);
        auth.freshness = Freshness::Valid;
        auth.broker = broker;
        Ok(())
    }

    async fn with_fresh_token<T, F, Fut>(&self, call: F) -> anyhow::Result<T>
    where
        F: Fn(BrokerClient) -> Fut,
        Fut: Future<Output = anyhow::Result<T>>,
    {
        if self.auth().freshness == Freshness::Stale {
            self.refresh().await?;
        }
        let broker = self.auth().broker.clone();
        match call(broker).await {
            Err(error) if is_auth_failure(&error) => {
                self.refresh().await?;
                let broker = self.auth().broker.clone();
                call(broker).await.map_err(refused)
            }
            other => other,
        }
    }

    pub(super) async fn acknowledge(
        &self,
        runner_request_id: &str,
    ) -> anyhow::Result<Acknowledgement> {
        let id = self.auth().id.clone();
        let id = &id;
        self.with_fresh_token(|broker| async move {
            broker
                .acknowledge_runner_request(id, runner_request_id, RunnerStatus::Busy)
                .await
        })
        .await
    }

    pub(super) async fn close(&self) {
        let id = self.auth().id.clone();
        let id = &id;
        let deleted = tokio::select! {
            biased;
            deleted = self.with_fresh_token(|broker| async move { broker.delete_session(id).await }) => Some(deleted),
            () = self.close_deadline() => None,
        };
        match deleted {
            Some(Ok(())) => {}
            Some(Err(error)) => eprintln!("warning: delete broker session: {error:#}"),
            None => eprintln!("warning: delete broker session: no answer in time"),
        }
    }

    async fn close_deadline(&self) {
        let after_shutdown = async {
            self.shutdown.cancelled().await;
            tokio::time::sleep(self.timeouts.shutdown_close).await;
        };
        tokio::select! {
            () = tokio::time::sleep(self.timeouts.close) => {}
            () = after_shutdown => {}
        }
    }
}
