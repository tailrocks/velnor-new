// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::broker::TrustedFacts;

pub(super) fn describe(facts: &TrustedFacts) -> String {
    format!(
        "repository {}({}) sha {} event {}",
        facts.repository.as_str(),
        facts.repository_id,
        facts.sha.as_str().get(..12).unwrap_or(facts.sha.as_str()),
        facts.event_name
    )
}
