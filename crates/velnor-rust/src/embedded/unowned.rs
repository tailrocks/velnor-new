// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{IncludeEvidence, Scan, is_rust_source, manifest_sources};
use crate::select::{claims, relative};
use crate::toml_file::table;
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
    let mut reads: BTreeSet<_> = manifest_sources(view, manifest)
        .into_iter()
        .cloned()
        .map(InputKey::Path)
        .collect();
    if opaque(view, manifest) {
        reads.insert(InputKey::Unresolved);
    }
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
        reads,
        seen: BTreeSet::new(),
        pending,
    }
    .run()
}

fn opaque(view: &RepoView, manifest: &RepoPath) -> bool {
    let Some(table) = view.files.get(manifest).and_then(|bytes| table(bytes).ok()) else {
        return true;
    };
    let package = table.get("package");
    let build = package.and_then(|package| package.get("build"));
    let enabled_build = match build {
        Some(toml::Value::Boolean(false)) => false,
        Some(_) => true,
        None => view
            .tracked_paths
            .contains(&manifest.sibling(&RepoPath::from_static("build.rs"))),
    };
    let proc_macro = table.get("lib").is_some_and(|lib| {
        if lib.as_table().is_none() {
            return true;
        }
        if lib
            .get("proc_macro")
            .is_some_and(|value| value.as_bool().is_none())
            || lib
                .get("proc-macro")
                .is_some_and(|value| value.as_bool().is_none())
            || lib
                .get("crate_type")
                .is_some_and(|value| crate_type(value).is_none())
            || lib
                .get("crate-type")
                .is_some_and(|value| crate_type(value).is_none())
        {
            return true;
        }
        match lib.get("crate-type").or_else(|| lib.get("crate_type")) {
            Some(value) => crate_type(value).unwrap_or(true),
            None => lib
                .get("proc-macro")
                .or_else(|| lib.get("proc_macro"))
                .is_some_and(|value| value.as_bool() != Some(false)),
        }
    });
    enabled_build || proc_macro
}

fn crate_type(value: &toml::Value) -> Option<bool> {
    let types = value.as_array().filter(|types| !types.is_empty())?;
    let mut opaque = false;
    for item in types {
        match item.as_str()? {
            "proc-macro" => opaque = true,
            "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" => {}
            _ => return None,
        }
    }
    Some(opaque)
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
