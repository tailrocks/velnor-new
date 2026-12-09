// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{CacheKey, Host, Job, RepoFacts, StepKind, ToolsAnchor, ToolsScope, ToolsTree};

// helper-gate: first in tools-v0.1.125 via 596b1c5b08
const TOOLS_CARGO_BIN_HELPER: (u64, u64, u64) = (0, 1, 125);

pub(crate) fn stores_cargo_proxies(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(TOOLS_CARGO_BIN_HELPER))
}

fn tools_cache_tree(facts: &RepoFacts) -> ToolsTree {
    if stores_cargo_proxies(facts) {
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

pub(crate) fn tools_scope(job: &Job) -> Option<ToolsScope> {
    let targets: BTreeSet<String> = job
        .steps
        .iter()
        .filter_map(|step| match &step.kind {
            StepKind::RustTargets(targets) => Some(targets.iter().cloned()),
            _ => None,
        })
        .flatten()
        .collect();
    (!targets.is_empty()).then(|| ToolsScope::new(targets))
}

pub(crate) fn scope_tools(jobs: &mut [Job]) {
    for job in jobs {
        let Some(scope) = tools_scope(job) else {
            continue;
        };
        for step in &mut job.steps {
            match &mut step.kind {
                StepKind::ToolsLocal(_, _, found) => *found = Some(scope.clone()),
                StepKind::CacheRestore(key)
                | StepKind::CacheLookup(key)
                | StepKind::CacheSave(key) => scope_key(key, &scope),
                _ => {}
            }
        }
    }
}

fn scope_key(key: &mut CacheKey, scope: &ToolsScope) {
    let CacheKey::Tools { host, anchor, tree } = key else {
        return;
    };
    *key = CacheKey::ScopedTools {
        host: *host,
        anchor: anchor.clone(),
        tree: *tree,
        scope: scope.clone(),
    };
}

pub(crate) fn require_verified_tools(facts: &RepoFacts, jobs: &mut [Job]) {
    if !stores_cargo_proxies(facts) {
        return;
    }
    for job in jobs {
        let verify = job.steps.iter().position(
            |step| matches!(step.kind, StepKind::ToolsLocal(verb, _, _) if verb.checks_tools()),
        );
        for step in verify.map_or(&mut [][..], |at| &mut job.steps[at + 1..]) {
            step.when = step.when.after_verified_tools();
        }
    }
}
