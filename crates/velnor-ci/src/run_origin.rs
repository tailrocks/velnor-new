// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct RunRepository {
    full_name: String,
}

#[derive(Debug, Deserialize)]
struct Linked {
    number: u64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RunOrigin {
    head_repository: Option<RunRepository>,
    #[serde(default)]
    pull_requests: Vec<Linked>,
}

impl RunOrigin {
    pub(crate) fn is_of(&self, repository: &str, number: u64) -> bool {
        self.head_repository
            .as_ref()
            .is_some_and(|source| source.full_name == repository)
            && matches!(self.pull_requests.as_slice(), [only] if only.number == number)
    }
}
