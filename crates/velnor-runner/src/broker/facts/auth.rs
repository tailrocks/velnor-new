// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{PullRequestHead, TrustedEvent, TrustedFacts};

impl TrustedFacts {
    fn trusted_store_event(&self) -> bool {
        matches!(
            (self.event_name.as_str(), &self.event),
            (
                "push" | "schedule" | "workflow_dispatch" | "repository_dispatch" | "release",
                TrustedEvent::Branch { .. } | TrustedEvent::Tag { .. },
            )
        )
    }

    pub(crate) fn may_write_stores(&self) -> bool {
        self.trusted_store_event()
            || matches!(
                (self.event_name.as_str(), &self.event),
                (
                    "pull_request",
                    TrustedEvent::PullRequest {
                        head: PullRequestHead::SameRepository,
                        ..
                    },
                )
            )
    }

    pub(crate) fn may_publish_shared_tools(&self) -> bool {
        match (self.event_name.as_str(), &self.event) {
            (
                "push" | "schedule" | "workflow_dispatch" | "repository_dispatch",
                TrustedEvent::Branch { branch },
            ) => !self.default_branch.is_empty() && branch == &self.default_branch,
            ("push" | "release", TrustedEvent::Tag { name }) => !name.is_empty(),
            _ => false,
        }
    }
}
