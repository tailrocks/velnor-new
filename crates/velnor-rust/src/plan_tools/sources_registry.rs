// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RepoFacts, RunnerLabel, SourcesRegistry};

// helper-gate: first in tools-v0.1.125 via c1103d9f84
const DIRECT_SOURCES_HELPER: (u64, u64, u64) = (0, 1, 125);

pub(crate) fn sources_registry(facts: &RepoFacts, runner: &RunnerLabel) -> Option<SourcesRegistry> {
    match facts.config.crates_mirror.as_ref() {
        Some(mirror) if mirror.runner != *runner => (facts.config.hosted_runners.contains(runner)
            && facts
                .helper
                .as_ref()
                .is_some_and(|helper| helper.version().at_least(DIRECT_SOURCES_HELPER)))
        .then_some(SourcesRegistry::Direct),
        _ => Some(SourcesRegistry::Primary),
    }
}
