// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::launch::steady::{poll_cursor, steady_cursor};

const UNREADABLE_DELIVERIES: u32 = 12;

#[derive(Debug)]
pub(super) struct Cursor {
    redelivery: Duration,
    position: i64,
    retry_at: Option<Instant>,
    unreadable_deliveries: HashMap<i64, u32>,
}

impl Cursor {
    pub(super) fn new(redelivery: Duration) -> Self {
        Self {
            redelivery,
            position: 0,
            retry_at: None,
            unreadable_deliveries: HashMap::new(),
        }
    }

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
            self.retry_at.get_or_insert(now + self.redelivery);
        }
    }

    pub(super) fn unreadable_exhausted(&self, message_id: i64) -> bool {
        self.unreadable_deliveries
            .get(&message_id)
            .is_some_and(|deliveries| *deliveries >= UNREADABLE_DELIVERIES)
    }

    pub(super) fn unreadable_delivered(&mut self, message_id: i64) {
        let deliveries = self.unreadable_deliveries.entry(message_id).or_default();
        *deliveries = deliveries.saturating_add(1);
    }

    pub(super) fn processed(&mut self, message_id: i64) {
        self.unreadable_deliveries.remove(&message_id);
        if self.retry_at.is_none() {
            self.position = 0;
        } else if let Some(position) = steady_cursor(self.position, message_id) {
            self.position = position;
        }
    }
}
