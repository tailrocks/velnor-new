// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::resolve;
use crate::toml_file::table;
use crate::unowned::target_paths;
use std::collections::{BTreeMap, BTreeSet};
use velnor_model::{RepoPath, RepoView, RustRoot, UnownedPackage};

pub(super) fn manifest_sources<'a>(view: &'a RepoView, manifest: &RepoPath) -> Vec<&'a RepoPath> {
    let directory = manifest.parent();
    let base: Vec<_> = directory
        .as_ref()
        .map_or_else(Vec::new, |path| path.as_str().split('/').collect());
    view.files
        .get(manifest)
        .and_then(|bytes| table(bytes).ok())
        .into_iter()
        .flat_map(|manifest| {
            target_paths(&manifest)
                .filter_map(|path| resolve(view, &base, path))
                .collect::<Vec<_>>()
        })
        .filter_map(|path| view.tracked_paths.get(&path))
        .collect()
}

#[must_use]
pub fn target_source_files(view: &RepoView) -> Vec<RepoPath> {
    if !view.rust_metadata.is_empty()
        && let Ok(config) = crate::detect::config(view)
        && let Ok(discovery) = crate::roots::rust_roots(view, &config, false)
        && !discovery.roots.is_empty()
    {
        let unowned = crate::unowned::unowned(
            view,
            &discovery.roots,
            &discovery.targets,
            &discovery.local_patches,
        );
        return modeled_target_sources(view, &discovery.roots, &unowned)
            .into_iter()
            .collect();
    }
    all_target_sources(view).into_iter().collect()
}

fn all_target_sources(view: &RepoView) -> BTreeSet<RepoPath> {
    let mut paths: BTreeSet<RepoPath> = view
        .files
        .keys()
        .filter(|path| path.as_str().rsplit('/').next() == Some("Cargo.toml"))
        .flat_map(|manifest| manifest_sources(view, manifest).into_iter().cloned())
        .collect();
    paths.extend(
        view.rust_metadata
            .values()
            .flat_map(|metadata| &metadata.members)
            .flat_map(|member| &member.targets)
            .filter_map(|target| target.source.as_ref())
            .filter(|source| resolve(view, &[], source.as_str()).is_some())
            .cloned(),
    );
    paths
}

pub(crate) fn modeled_target_sources(
    view: &RepoView,
    roots: &[RustRoot],
    unowned: &BTreeMap<RepoPath, UnownedPackage>,
) -> BTreeSet<RepoPath> {
    if unowned.values().any(|package| package.unread.is_some()) {
        return all_target_sources(view);
    }
    let members = roots.iter().flat_map(|root| &root.members);
    let mut paths: BTreeSet<_> = members
        .clone()
        .map(|member| &member.manifest)
        .chain(unowned.keys())
        .flat_map(|manifest| manifest_sources(view, manifest).into_iter().cloned())
        .collect();
    paths.extend(
        members
            .flat_map(|member| &member.targets)
            .filter_map(|target| target.source.as_ref())
            .filter(|source| resolve(view, &[], source.as_str()).is_some())
            .cloned(),
    );
    paths
}
