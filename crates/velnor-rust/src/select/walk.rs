// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{AllTrigger, ChangeSet, InputKey, RepoFacts, RepoPath, SelectionReason};

use super::Graph;

#[derive(Default)]
pub(super) struct Walk<'a> {
    pub(super) triggers: Vec<Option<AllTrigger>>,
    pub(super) reasons: BTreeMap<&'a RepoPath, SelectionReason>,
    pub(super) reached: BTreeSet<&'a RepoPath>,
    queue: Vec<&'a RepoPath>,
    pub(super) unknown: BTreeSet<&'a RepoPath>,
    pub(super) unread: BTreeSet<&'a RepoPath>,
}

impl<'a> Walk<'a> {
    pub(super) fn seed(&mut self, manifest: &'a RepoPath, reason: SelectionReason) {
        self.reasons.entry(manifest).or_insert(reason);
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

pub(super) fn walk<'a>(facts: &'a RepoFacts, changes: &'a ChangeSet) -> Walk<'a> {
    let graph = Graph::new(facts, changes);
    let mut walk = Walk {
        triggers: vec![None; facts.rust_roots.len()],
        ..Walk::default()
    };
    for path in &changes.paths {
        graph.place(path, &mut walk);
    }
    if let Some(path) = changes.paths.first() {
        for (manifest, reads) in graph.patch_inputs {
            if graph.unread.contains(manifest) || reads.contains(&InputKey::Unresolved) {
                walk.seed(manifest, SelectionReason::Changed(path.clone()));
            }
        }
    }
    let mut possible = Vec::new();
    loop {
        while let Some(manifest) = walk.queue.pop() {
            let name = graph.nodes[manifest].name;
            let reason = if graph.unread.contains(manifest) {
                SelectionReason::DependsOnUnread(name.clone())
            } else {
                SelectionReason::DependsOn(name.clone())
            };
            for dependent in graph.dependents.get(manifest).into_iter().flatten() {
                walk.seed(dependent, reason.clone());
            }
            possible.extend(
                graph
                    .patch_dependents
                    .get(manifest)
                    .into_iter()
                    .flatten()
                    .map(|dependent| (*dependent, name)),
            );
            for unread in &graph.unread {
                walk.seed(unread, SelectionReason::DependsOn(name.clone()));
            }
        }
        let Some((dependent, patch)) = possible.pop() else {
            break;
        };
        walk.seed(
            dependent,
            SelectionReason::PossiblePatchDependency(patch.clone()),
        );
    }
    walk.unread = graph.unread;
    walk
}
