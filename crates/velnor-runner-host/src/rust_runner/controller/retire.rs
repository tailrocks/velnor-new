// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use super::connection::Service;
use super::sessions::{Cause, Closing, Unclosed, close_renewing};
use super::{Event, Run};
use crate::config::{ConnectionId, HostConfig};
use crate::readiness_scan::controller_config;

const CLOSE_RETRY: Duration = Duration::from_secs(5);

impl Run<'_> {
    pub(super) fn retire_removed(&mut self) {
        if !self.config_changed() {
            return;
        }
        let Some((next, config_sha256)) = controller_config(&self.cx.state) else {
            return;
        };
        let removed = removed_ids(&self.config, &next);
        if removed.is_empty() {
            return;
        }
        for live in &mut self.connections {
            if live.service == Service::Serving && removed.contains(&live.binding.connection_id) {
                live.service = Service::Retired;
            }
        }
        if only_removes(&self.config, &removed, &next) {
            self.config = next;
            self.cx.config_sha256 = config_sha256;
        }
    }

    pub(super) fn restart_due(&self) -> bool {
        let retiring = self
            .connections
            .iter()
            .any(|live| live.service == Service::Retired);
        let stranded = self.connections.iter().any(|live| {
            live.service != Service::Serving
                && self
                    .config
                    .connection(&live.binding.connection_id)
                    .is_some()
        });
        (self.config_changed() || stranded) && !retiring
    }

    pub(super) fn close_retired(&mut self) {
        let now = Instant::now();
        for (index, live) in self.connections.iter_mut().enumerate() {
            if live.service != Service::Retired
                || live.closing
                || live.batch.is_some()
                || live.refreshing
                || now < live.close_due
                || self.slots.held_by(index) > 0
            {
                continue;
            }
            live.closing = true;
            let closing = Closing::new(
                (
                    live.admin.clone(),
                    live.scale_set_id,
                    live.session.session_id.clone(),
                    live.close_history,
                ),
                live.pat.clone(),
                live.binding.clone(),
            );
            self.tasks.spawn(async move {
                Event::Closed {
                    connection: index,
                    result: close_renewing(closing).await,
                }
            });
        }
    }

    pub(super) fn on_closed(&mut self, connection: usize, result: Option<Unclosed>) {
        let Some(live) = self.connections.get_mut(connection) else {
            return;
        };
        live.closing = false;
        let Some(unclosed) = result else {
            live.service = Service::Closed;
            return;
        };
        let (admin, _, _, history) = unclosed.closing.session;
        live.admin = admin;
        live.close_history = history;
        if unclosed.cause == Cause::Failed {
            live.close_due = Instant::now() + CLOSE_RETRY;
        }
    }
}

fn removed_ids(current: &HostConfig, next: &HostConfig) -> Vec<ConnectionId> {
    current
        .connections()
        .iter()
        .map(|connection| connection.connection_id.clone())
        .filter(|id| next.connection(id).is_none())
        .collect()
}

fn only_removes(current: &HostConfig, removed: &[ConnectionId], next: &HostConfig) -> bool {
    let mut trimmed = current.clone();
    removed
        .iter()
        .all(|id| trimmed.remove_connection(id).is_ok())
        && trimmed == *next
}
