// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

pub const ADMITTED_EVENTS: [&str; 3] = ["pull_request", "push", "merge_group"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Unchanged,
    Fenced,
    Hosted,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Routing {
    #[default]
    Unchanged,
    Admitted {
        hosted: BTreeSet<String>,
    },
}

impl Routing {
    #[must_use]
    pub fn route(&self, job: &str) -> Route {
        match self {
            Self::Unchanged => Route::Unchanged,
            Self::Admitted { hosted } if hosted.contains(job) => Route::Hosted,
            Self::Admitted { .. } => Route::Fenced,
        }
    }
}
