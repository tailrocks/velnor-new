// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CacheKey, Host, RepoFacts, ToolsAnchor, ToolsTree};

const TOOLS_CARGO_BIN_HELPER: (u64, u64, u64) = (0, 1, 125);

fn tools_cache_tree(facts: &RepoFacts) -> ToolsTree {
    if facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(TOOLS_CARGO_BIN_HELPER))
    {
        ToolsTree::WithCargoProxies
    } else {
        ToolsTree::Standard
    }
}

pub(crate) fn tools_cache_key(facts: &RepoFacts, anchor: ToolsAnchor) -> CacheKey {
    CacheKey::Tools {
        host: Host,
        anchor,
        tree: tools_cache_tree(facts),
    }
}
