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
    Uncertain,
    Failed,
}

pub(super) struct Closing {
    pub(super) session: OpenSession,
    pat: Zeroizing<String>,
    binding: RepositoryConnection,
}

impl Closing {
    pub(super) fn new(
        session: OpenSession,
        pat: Zeroizing<String>,
        binding: RepositoryConnection,
    ) -> Self {
        Self {
            session,
            pat,
            binding,
        }
    }
}

pub(super) struct Unclosed {
    pub(super) closing: Closing,
    pub(super) cause: Cause,
}

async fn close_once(closing: Closing) -> Option<Unclosed> {
    let (admin, id, session_id, history) = closing.session.clone();
    let closed = blocking(move || Ok(github::close_session(&admin, id, &session_id, history)));
    match closed.await {
        Ok(Close::Closed) => None,
        Ok(Close::Held {
            history,
            cause,
            fault,
        }) => {
            eprintln!("rust-runner session close held: {fault}");
            let (admin, id, session_id, _) = closing.session;
            Some(Unclosed {
                closing: Closing {
                    session: (admin, id, session_id, history),
                    ..closing
                },
                cause,
            })
        }
        Err(error) => {
            eprintln!("rust-runner session close held: {error}");
            Some(Unclosed {
                closing,
                cause: Cause::Failed,
            })
        }
    }
}

async fn renewed(unclosed: Unclosed) -> Closing {
    let Unclosed { closing, .. } = unclosed;
    let (pat, binding) = (closing.pat.clone(), closing.binding.clone());
    let deadline = github::close_deadline();
    let renewed =
        blocking(move || github::renew_admin(&pat, &binding, Renewal::Identity, Some(deadline)))
            .await;
    match renewed {
        Ok(admin) => {
            let (_, id, session_id, history) = closing.session;
            Closing {
                session: (admin, id, session_id, history),
                ..closing
            }
        }
        Err(error) => {
            eprintln!("rust-runner admin renewal held: {error}");
            closing
        }
    }
}

pub(super) async fn close_renewing(closing: Closing) -> Option<Unclosed> {
    let unclosed = close_once(closing).await?;
    if unclosed.cause != Cause::Failed {
        return Some(unclosed);
    }
    close_once(renewed(unclosed).await).await
}

pub(super) async fn close_all(closings: Vec<Closing>) -> Vec<Unclosed> {
    futures_util::future::join_all(closings.into_iter().map(close_renewing))
        .await
        .into_iter()
        .flatten()
        .collect()
}

impl Run<'_> {
    pub(super) async fn close_sessions(&mut self) {
        let closings = self
            .connections
            .iter()
            .filter(|live| live.service != Service::Closed)
            .map(|live| {
                Closing::new(
                    (
                        live.admin.clone(),
                        live.scale_set_id,
                        live.session.session_id.clone(),
                        live.close_history,
                    ),
                    live.pat.clone(),
                    live.binding.clone(),
                )
            })
            .collect();
        close_all(closings).await;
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
