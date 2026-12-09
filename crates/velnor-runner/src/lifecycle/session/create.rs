// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    CLOCK_SKEW_ATTEMPTS, SESSION_CONFLICT_ATTEMPTS, Session, api_status, is_retriable, refused,
    session_id,
};
use crate::exec::JobCancel;
use crate::protocol::{
    BrokerErrorCategory, OAuthErrorKind, broker_error_category, oauth_error_kind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Established {
    Created,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Token {
    Missing,
    Held,
    Rejected,
    Fresh,
}

impl Token {
    fn after_sign_in(self) -> Option<Self> {
        match self {
            Self::Missing => Some(Self::Held),
            Self::Rejected => Some(Self::Fresh),
            Self::Held | Self::Fresh => None,
        }
    }
}

#[derive(Default)]
struct Failures {
    conflicts: u32,
    clock_skews: u32,
}

impl Failures {
    fn allow_retry(&mut self, error: &anyhow::Error) -> bool {
        if !is_retriable(error) {
            return false;
        }
        if oauth_error_kind(error) == Some(OAuthErrorKind::ClockSkew) {
            self.clock_skews += 1;
            return self.clock_skews < CLOCK_SKEW_ATTEMPTS;
        }
        if broker_error_category(error) == Some(BrokerErrorCategory::Conflict) {
            self.conflicts += 1;
            return self.conflicts < SESSION_CONFLICT_ATTEMPTS;
        }
        true
    }
}

impl Session {
    pub(super) async fn establish(
        &self,
        mut token: Token,
        shutdown: &JobCancel,
    ) -> anyhow::Result<Established> {
        let mut failures = Failures::default();
        loop {
            if let Some(signed_in) = token.after_sign_in() {
                let refreshed = tokio::select! {
                    biased;
                    () = shutdown.cancelled() => return Ok(Established::Shutdown),
                    refreshed = self.refresh() => refreshed,
                };
                match refreshed {
                    Ok(()) => token = signed_in,
                    Err(error) => {
                        self.wait_to_retry(&mut failures, error, shutdown).await?;
                        continue;
                    }
                }
            }
            if shutdown.is_cancelled() {
                return Ok(Established::Shutdown);
            }
            let broker = self.auth().broker.clone();
            let abandoned = async {
                shutdown.cancelled().await;
                tokio::time::sleep(self.timeouts.create_grace).await;
            };
            let created = tokio::select! {
                biased;
                created = broker.create_session(&self.template) => created.and_then(session_id),
                () = abandoned => return Ok(Established::Shutdown),
            };
            let error = match created {
                Ok(id) => {
                    self.auth().id = id;
                    return Ok(Established::Created);
                }
                Err(error) => error,
            };
            if api_status(&error) == Some(401) {
                if token == Token::Fresh {
                    return Err(refused(error));
                }
                token = Token::Rejected;
                continue;
            }
            token = Token::Held;
            self.wait_to_retry(&mut failures, error, shutdown).await?;
        }
    }

    async fn wait_to_retry(
        &self,
        failures: &mut Failures,
        error: anyhow::Error,
        shutdown: &JobCancel,
    ) -> anyhow::Result<()> {
        if !failures.allow_retry(&error) {
            return Err(error);
        }
        eprintln!("warning: creating the broker session failed, retrying: {error:#}");
        tokio::select! {
            biased;
            () = shutdown.cancelled() => {}
            () = tokio::time::sleep(self.retry_interval) => {}
        }
        Ok(())
    }
}
