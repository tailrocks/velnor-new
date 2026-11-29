// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use crate::launch::steady::{RETRY, poll_cursor, steady_cursor};

const SOURCE_DEFERRALS: u32 = 12;

#[derive(Debug, Default)]
pub(super) struct Cursor {
    position: i64,
    retry_at: Option<Instant>,
    source_deferrals: Option<(i64, u32)>,
}

impl Cursor {
    pub(super) fn for_poll(&mut self, now: Instant) -> i64 {
        let due = self.retry_at.is_some_and(|at| now >= at);
        self.position = poll_cursor(self.position, self.retry_at, now);
        if due {
            self.retry_at = None;
        }
        self.position
    }

    pub(super) const fn holds_deferred(&self) -> bool {
        self.retry_at.is_some()
    }

    pub(super) fn deferred(&mut self, message_id: i64, now: Instant) {
        if let Some(position) = steady_cursor(self.position, message_id) {
            self.position = position;
            self.retry_at.get_or_insert(now + RETRY);
        }
    }

    pub(super) fn source_may_defer(&mut self, message_id: i64) -> bool {
        let deferrals = match self.source_deferrals {
            Some((id, count)) if id == message_id => count,
            _ => 0,
        };
        if deferrals >= SOURCE_DEFERRALS {
            return false;
        }
        self.source_deferrals = Some((message_id, deferrals + 1));
        true
    }

    pub(super) fn processed(&mut self, message_id: i64) {
        self.source_deferrals = None;
        if self.retry_at.is_none() {
            self.position = 0;
        } else if let Some(position) = steady_cursor(self.position, message_id) {
            self.position = position;
        }
    }
}
