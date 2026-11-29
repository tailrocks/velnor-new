// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{IncludeEvidence, Scan, is_rust_source, manifest_sources};
use crate::select::{claims, relative};
use std::collections::BTreeSet;
use velnor_model::{InputKey, RepoPath, RepoView, RustRoot};

pub(crate) fn unowned_reads(
    view: &RepoView,
    manifest: &RepoPath,
    roots: &[RustRoot],
) -> BTreeSet<InputKey> {
    let directory = manifest.parent();
    let pending: Vec<_> = unowned_source_files(view, manifest, roots)
        .into_iter()
        .filter_map(|path| view.tracked_paths.get(&path))
        .collect();
    Scan {
        view,
        directory: directory.as_ref(),
        evidence: IncludeEvidence::SourceOnly,
        strict: true,
        has_owned: roots.iter().any(|root| !root.members.is_empty()),
        nested_owned: roots
            .iter()
            .flat_map(|root| &root.members)
            .filter_map(|member| member.directory.as_ref())
            .filter(|child| relative(directory.as_ref(), child).is_some())
            .cloned()
            .collect(),
        reads: manifest_sources(view, manifest)
            .into_iter()
            .cloned()
            .map(InputKey::Path)
            .collect(),
        seen: BTreeSet::new(),
        pending,
    }
    .run()
}

#[must_use]
pub fn unowned_source_files(
    view: &RepoView,
    manifest: &RepoPath,
    roots: &[RustRoot],
) -> Vec<RepoPath> {
    let directory = manifest.parent();
    let nested: Vec<_> = roots
        .iter()
        .flat_map(|root| &root.members)
        .filter_map(|member| member.directory.as_ref())
        .filter(|child| relative(directory.as_ref(), child).is_some())
        .collect();
    let mut sources: Vec<_> = view
        .tracked_paths
        .iter()
        .filter(|path| {
            is_rust_source(path)
                && claims(directory.as_ref(), directory.is_some(), path)
                && !nested
                    .iter()
                    .any(|child| relative(Some(child), path).is_some())
        })
        .cloned()
        .collect();
    sources.extend(manifest_sources(view, manifest).into_iter().cloned());
    sources.sort();
    sources.dedup();
    sources
}
