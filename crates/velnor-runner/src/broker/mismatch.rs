// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::job_message::AgentJobRequestMessage;

use super::facts::{FactsError, TrustedFacts};

impl TrustedFacts {
    pub(crate) fn mismatch(&self, message: &AgentJobRequestMessage) -> Option<String> {
        let claim = match Self::from_job_message(message) {
            Ok(claim) => claim,
            Err(FactsError::Missing { field } | FactsError::Invalid { field, .. }) => {
                return Some(field.to_owned());
            }
            Err(_) => return Some("context".to_owned()),
        };
        [
            ("repository_id", claim.repository_id == self.repository_id),
            ("run_id", claim.run_id == self.run_id),
            ("run_attempt", claim.run_attempt == self.run_attempt),
            ("sha", claim.sha == self.sha),
            ("ref", claim.git_ref() == self.git_ref()),
        ]
        .into_iter()
        .find_map(|(field, same)| (!same).then(|| field.to_owned()))
    }
}
