// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::Run;
use super::batch::Batch;

impl Run<'_> {
    pub(super) fn source_may_defer(&mut self, connection: usize) -> bool {
        self.connections
            .get_mut(connection)
            .and_then(|live| {
                let message_id = live.batch.as_ref().map(Batch::message_id)?;
                Some(live.cursor.source_may_defer(message_id))
            })
            .unwrap_or(true)
    }
}
