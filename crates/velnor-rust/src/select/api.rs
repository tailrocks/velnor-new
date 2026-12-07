// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{ChangeSet, RepoFacts, RepoPath, RustSelection, Unread};

use super::walk;

#[must_use]
pub fn select(facts: &RepoFacts, changes: &ChangeSet) -> BTreeMap<RepoPath, RustSelection> {
    let walk = walk(facts, changes);
    facts
        .rust_roots
        .iter()
        .zip(walk.triggers)
        .map(|(root, trigger)| {
            let selection = match trigger {
                Some(trigger) => RustSelection::All(trigger),
                None => RustSelection::of(
                    root.members
                        .iter()
                        .filter_map(|member| {
                            let reason = walk.reasons.get(&member.manifest)?;
                            Some((member.name.clone(), reason.clone()))
                        })
                        .collect(),
                    root.members.len(),
                ),
            };
            (root.manifest.clone(), selection)
        })
        .collect()
}

#[must_use]
pub fn unknown_paths(facts: &RepoFacts, changes: &ChangeSet) -> BTreeSet<RepoPath> {
    walk(facts, changes).unknown.into_iter().cloned().collect()
}

#[must_use]
pub fn unread_packages(facts: &RepoFacts, changes: &ChangeSet) -> BTreeMap<RepoPath, Unread> {
    let walk = walk(facts, changes);
    walk.unread
        .into_iter()
        .filter(|manifest| walk.reached.contains(manifest))
        .map(|manifest| {
            let unread = facts
                .unowned
                .get(manifest)
                .and_then(|package| package.unread.clone())
                .unwrap_or(Unread::Missing);
            (manifest.clone(), unread)
        })
        .collect()
}
