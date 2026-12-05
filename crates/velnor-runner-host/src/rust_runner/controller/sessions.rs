// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use velnor_runner_github::QueueSession;

use super::connection::{Live, Service};
use super::{Event, Run, blocking, github};
use crate::launch_blocking::ListenFault;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CloseHistory {
    Untried,
    MaybeApplied,
}

pub(super) enum Close {
    Closed,
    Held {
        history: CloseHistory,
        fault: ListenFault,
    },
}

pub(super) type OpenSession = (github::Admin, i64, String, CloseHistory);

pub(super) async fn close_all(sessions: Vec<OpenSession>) -> Vec<OpenSession> {
    let closes = sessions.into_iter().map(|session| async move {
        let (admin, id, session_id, history) = session.clone();
        match blocking(move || Ok(github::close_session(&admin, id, &session_id, history))).await {
            Ok(Close::Closed) => None,
            Ok(Close::Held { history, fault }) => {
                eprintln!("rust-runner session close held: {fault}");
                Some((session.0, session.1, session.2, history))
            }
            Err(error) => {
                eprintln!("rust-runner session close held: {error}");
                Some(session)
            }
        }
    });
    futures_util::future::join_all(closes)
        .await
        .into_iter()
        .flatten()
        .collect()
}

async fn renewed_for_close(connections: &[Live], held: Vec<OpenSession>) -> Vec<OpenSession> {
    let renewals = held.into_iter().map(|session| async move {
        let Some(live) = connections
            .iter()
            .find(|live| live.session.session_id == session.2)
        else {
            return session;
        };
        let (pat, binding) = (live.pat.clone(), live.binding.clone());
        match blocking(move || github::renew_admin(&pat, &binding, Service::Retired)).await {
            Ok(admin) => (admin, session.1, session.2, session.3),
            Err(error) => {
                eprintln!("rust-runner admin renewal held: {error}");
                session
            }
        }
    });
    futures_util::future::join_all(renewals).await
}

impl Run<'_> {
    pub(super) async fn close_sessions(&mut self) {
        let sessions = self
            .connections
            .iter()
            .filter(|live| live.service != Service::Closed)
            .map(|live| {
                (
                    live.renewal_failed(),
                    (
                        live.admin.clone(),
                        live.scale_set_id,
                        live.session.session_id.clone(),
                        live.close_history,
                    ),
                )
            });
        let (stale, mut sessions): (Vec<_>, Vec<_>) = sessions.partition(|(failed, _)| *failed);
        let stale = stale.into_iter().map(|(_, session)| session).collect();
        sessions.extend(
            renewed_for_close(&self.connections, stale)
                .await
                .into_iter()
                .map(|session| (false, session)),
        );
        close_all(sessions.into_iter().map(|(_, session)| session).collect()).await;
    }

    pub(super) fn spawn_due_renewals(&mut self) {
        let now = Instant::now();
        for (index, live) in self.connections.iter_mut().enumerate() {
            if live.service == Service::Closed || live.refreshing || now < live.admin_due {
                continue;
            }
            live.refreshing = true;
            let (pat, binding, service) = (live.pat.clone(), live.binding.clone(), live.service);
            self.tasks.spawn(async move {
                let result = blocking(move || github::renew_admin(&pat, &binding, service)).await;
                Event::Renewed {
                    connection: index,
                    result,
                }
            });
        }
    }

    pub(super) fn spawn_refresh(&mut self, connection: usize) {
        if self.stopping {
            return;
        }
        let Some(live) = self.connections.get_mut(connection) else {
            return;
        };
        live.refreshing = true;
        let (pat, binding, admin) = (live.pat.clone(), live.binding.clone(), live.admin.clone());
        let (id, session_id) = (live.scale_set_id, live.session.session_id.clone());
        let service = live.service;
        self.tasks.spawn(async move {
            let result =
                blocking(move || github::refresh(&pat, &binding, &admin, id, &session_id, service))
                    .await;
            Event::Refreshed { connection, result }
        });
    }

    pub(super) fn on_refreshed(
        &mut self,
        connection: usize,
        result: Result<(github::Admin, QueueSession), ListenFault>,
    ) -> Result<(), ListenFault> {
        let Some(live) = self.connections.get_mut(connection) else {
            return Ok(());
        };
        if let Err(error) = &result {
            eprintln!("rust-runner session refresh held: {error}");
        }
        live.refreshed(Instant::now(), result.ok())
    }

    pub(super) fn on_renewed(
        &mut self,
        connection: usize,
        result: Result<github::Admin, ListenFault>,
    ) {
        let Some(live) = self.connections.get_mut(connection) else {
            return;
        };
        if let Err(error) = &result {
            eprintln!("rust-runner admin renewal held: {error}");
        }
        live.renewed(Instant::now(), result.ok());
    }
}
