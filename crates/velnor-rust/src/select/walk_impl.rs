// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{AllTrigger, RepoPath, SelectionReason};

impl<'a> super::Walk<'a> {
    pub(super) fn seed(&mut self, manifest: &'a RepoPath, reason: SelectionReason) {
        self.reasons.entry(manifest).or_insert(reason);
        self.reach(manifest);
    }

    fn reach(&mut self, manifest: &'a RepoPath) {
        if self.reached.insert(manifest) {
            self.queue.push(manifest);
        }
    }

    pub(super) fn trigger(&mut self, trigger: &AllTrigger) {
        for slot in &mut self.triggers {
            slot.get_or_insert_with(|| trigger.clone());
        }
    }
}
