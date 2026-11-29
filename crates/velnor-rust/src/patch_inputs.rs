// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use velnor_model::{InputKey, LocalPatches, RepoPath, RepoView, RustRoot, UnownedPackage};

use crate::embedded::unowned_reads;

pub(crate) fn patch_inputs(
    view: &RepoView,
    roots: &[RustRoot],
    unowned: &BTreeMap<RepoPath, UnownedPackage>,
    local_patches: &BTreeMap<RepoPath, LocalPatches>,
) -> BTreeMap<RepoPath, BTreeSet<InputKey>> {
    if local_patches.is_empty() {
        return BTreeMap::new();
    }
    let members: BTreeMap<_, _> = roots
        .iter()
        .flat_map(|root| &root.members)
        .map(|member| (&member.manifest, &member.dependencies))
        .collect();
    let mut pending: Vec<_> = local_patches
        .values()
        .flat_map(|patches| patches.targets.keys())
        .collect();
    let mut inputs = BTreeMap::new();
    while let Some(manifest) = pending.pop() {
        let Entry::Vacant(entry) = inputs.entry(manifest.clone()) else {
            continue;
        };
        let package = unowned.get(manifest);
        entry.insert(package.map_or_else(BTreeSet::new, |_| unowned_reads(view, manifest)));
        let dependencies = members
            .get(manifest)
            .copied()
            .or_else(|| package.map(|package| &package.dependencies));
        pending.extend(
            dependencies
                .into_iter()
                .flatten()
                .map(|edge| &edge.manifest),
        );
    }
    inputs
}
