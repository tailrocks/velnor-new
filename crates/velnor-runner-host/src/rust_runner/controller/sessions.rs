// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use velnor_runner_github::QueueSession;
use zeroize::Zeroizing;

use super::connection::Service;
use super::github::Renewal;
use super::{Event, Run, blocking, github};
use crate::config::RepositoryConnection;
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
        cause: Cause,
        fault: ListenFault,
    },
}

pub(super) type OpenSession = (github::Admin, i64, String, CloseHistory);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cause {
    NotFound,
    Failed,
}

pub(super) struct Unclosed {
    pub(super) session: OpenSession,
    pub(super) cause: Cause,
}

pub(super) async fn close_each(sessions: Vec<OpenSession>) -> Vec<Unclosed> {
    let closes = sessions.into_iter().map(|session| async move {
        let (admin, id, session_id, history) = session.clone();
        match blocking(move || Ok(github::close_session(&admin, id, &session_id, history))).await {
            Ok(Close::Closed) => None,
            Ok(Close::Held {
                history,
                cause,
                fault,
            }) => {
                eprintln!("rust-runner session close held: {fault}");
                Some(Unclosed {
                    session: (session.0, session.1, session.2, history),
                    cause,
                })
            }
            Err(error) => {
                eprintln!("rust-runner session close held: {error}");
                Some(Unclosed {
                    session,
                    cause: Cause::Failed,
                })
            }
        }
    });
    futures_util::future::join_all(closes)
        .await
        .into_iter()
        .flatten()
        .collect()
}

pub(super) async fn renew_failed<F>(held: Vec<Unclosed>, owner: F) -> Vec<Unclosed>
where
    F: Fn(&str) -> Option<(Zeroizing<String>, RepositoryConnection)>,
{
    let owner = &owner;
    let deadline = github::close_deadline();
    let renewals = held.into_iter().map(|unclosed| async move {
        if unclosed.cause != Cause::Failed {
            return unclosed;
        }
        let session = unclosed.session;
        let Some((pat, binding)) = owner(&session.2) else {
            return Unclosed {
                session,
                ..unclosed
            };
        };
        let renewed = blocking(move || {
            github::renew_admin(&pat, &binding, Renewal::Identity, Some(deadline))
        })
        .await;
        match renewed {
            Ok(admin) => Unclosed {
                session: (admin, session.1, session.2, session.3),
                cause: unclosed.cause,
            },
            Err(error) => {
                eprintln!("rust-runner admin renewal held: {error}");
                Unclosed {
                    session,
                    ..unclosed
                }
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
                    live.admin.clone(),
                    live.scale_set_id,
                    live.session.session_id.clone(),
                    live.close_history,
                )
            })
            .collect();
        let held = close_each(sessions).await;
        let connections = &self.connections;
        let renewed = renew_failed(held, |session_id| {
            connections
                .iter()
                .find(|live| live.session.session_id == session_id)
                .map(|live| (live.pat.clone(), live.binding.clone()))
        })
        .await;
        let retry = renewed
            .into_iter()
            .filter(|unclosed| unclosed.cause == Cause::Failed)
            .map(|unclosed| unclosed.session)
            .collect();
        close_each(retry).await;
    }

    pub(super) fn spawn_due_renewals(&mut self) {
        let now = Instant::now();
        for (index, live) in self.connections.iter_mut().enumerate() {
            if live.service == Service::Closed || live.refreshing || now < live.admin_due {
                continue;
            }
            live.refreshing = true;
            let (pat, binding, renewal) = (
                live.pat.clone(),
                live.binding.clone(),
                Renewal::from(live.service),
            );
            self.tasks.spawn(async move {
                let result =
                    blocking(move || github::renew_admin(&pat, &binding, renewal, None)).await;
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
        let renewal = Renewal::from(live.service);
        self.tasks.spawn(async move {
            let result =
                blocking(move || github::refresh(&pat, &binding, &admin, id, &session_id, renewal))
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
