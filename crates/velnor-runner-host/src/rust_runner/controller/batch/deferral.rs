// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Refusal, Run};

impl Run<'_> {
    pub(super) fn refuse(&mut self, connection: usize, refusal: Refusal) -> &'static str {
        match refusal {
            Refusal::Blocked(_) => "blocked",
            Refusal::Unavailable(_) => {
                self.defer(connection);
                "deferred"
            }
            Refusal::Unreadable(_) if self.unreadable_exhausted(connection) => "blocked",
            Refusal::Unreadable(_) => {
                self.defer(connection);
                if let Some(batch) = self
                    .connections
                    .get_mut(connection)
                    .and_then(|live| live.batch.as_mut())
                {
                    batch.unreadable = true;
                }
                "deferred"
            }
        }
    }

    fn unreadable_exhausted(&self, connection: usize) -> bool {
        self.connections.get(connection).is_some_and(|live| {
            live.batch
                .as_ref()
                .is_some_and(|batch| live.cursor.unreadable_exhausted(batch.parsed.message_id))
        })
    }
}
