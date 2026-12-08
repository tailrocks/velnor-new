// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use velnor_model::{
    OptionalSteps, RepoFacts, RepoPath, RepoView, RustRoot, SkipReason, StepNeed, Target,
    TargetKind,
};

mod markdown;
pub(crate) mod modules;
mod scan;
pub(crate) mod tokens;

use self::modules::{
    ModuleChildren, ModuleFile, ModuleWalk, directory_of, relative_path, resolve_tracked,
};
use self::scan::Found;
use self::tokens::tokens;
use crate::config::excluded;
use crate::config_exclude::InferredSources;
use crate::detect::config;
use crate::error::DetectError;
use crate::roots::is_cargo_config;
use crate::select::relative;

pub fn load_module_sources<E>(
    view: &mut RepoView,
    mut read: impl FnMut(&RepoPath) -> Result<Option<Vec<u8>>, E>,
    invalid: impl FnOnce(DetectError) -> E,
) -> Result<(), E> {
    let config = config(view).map_err(invalid)?;
    let members: Vec<_> = view
        .rust_metadata
        .iter()
        .filter(|(root, _)| !excluded(&config, root))
        .flat_map(|(_, metadata)| &metadata.members)
        .collect();
    let targets = members
        .iter()
        .flat_map(|member| &member.targets)
        .filter_map(|target| target.source.as_ref())
        .collect::<BTreeSet<_>>();
    let inferred = InferredSources::new(&config, &view.tracked_paths);
    let mut walk = ModuleWalk::new(
        view.tracked_paths
            .iter()
            .filter(|path| {
                !view.symlinks.contains(path)
                    && !view.gitlinks.contains(path)
                    && (targets.contains(path)
                        || (is_rust(path, &targets)
                            && (inferred.contains(None, None, path)
                                || members.iter().any(|member| {
                                    inferred.contains(
                                        member.manifest.parent().as_ref(),
                                        Some(&member.manifest),
                                        path,
                                    )
                                }))))
            })
            .map(|path| (path, targets.contains(path), ())),
    );
    while let Some((file, ())) = walk.next() {
        if !view.files.contains_key(&file.path)
            && let Some(bytes) = read(&file.path)?
        {
            view.files.insert(file.path.clone(), bytes);
        }
        walk.extend(
            tracked_children(view, &file)
                .files
                .into_iter()
                .map(|(child, _)| (child, ())),
        );
    }
    Ok(())
}

#[must_use]
pub fn root_sources(facts: &RepoFacts, root: &RustRoot, view: &RepoView) -> Option<Vec<RepoPath>> {
    sources_of(facts, root, view, true)
}

#[must_use]
pub fn member_sources(
    facts: &RepoFacts,
    root: &RustRoot,
    view: &RepoView,
) -> Option<Vec<RepoPath>> {
    sources_of(facts, root, view, false)
}

fn sources_of(
    facts: &RepoFacts,
    root: &RustRoot,
    view: &RepoView,
    whole_folder: bool,
) -> Option<Vec<RepoPath>> {
    let tracked = &view.tracked_paths;
    let own = root.manifest.parent();
    let nested: Vec<Option<RepoPath>> = facts
        .rust_roots
        .iter()
        .map(|other| other.manifest.parent())
        .filter(|other| *other != own && contains(own.as_ref(), other.as_ref()))
        .collect();
    let read: Vec<Option<&RepoPath>> = facts
        .compile_inputs
        .iter()
        .filter(|(_, owners)| {
            owners.iter().any(|owner| {
                root.members
                    .iter()
                    .any(|member| owner.is(&member.name, &member.manifest))
            })
        })
        .map(|(key, _)| key.path())
        .collect();
    if read.iter().any(Option::is_none) {
        return None;
    }
    let manifests: BTreeSet<&RepoPath> = root
        .members
        .iter()
        .map(|member| &member.manifest)
        .chain([&root.manifest])
        .collect();
    let targets = target_sources(root);
    if root
        .members
        .iter()
        .flat_map(|member| &member.targets)
        .filter(|target| target.kinds.iter().copied().any(documented))
        .any(|target| {
            target
                .source
                .as_ref()
                .is_none_or(|source| !tracked.contains(source))
        })
    {
        return None;
    }
    let inferred = InferredSources::new(&facts.config, tracked);
    let mut sources = tracked
        .iter()
        .filter(|path| {
            let config_base = path.parent().and_then(|folder| folder.parent());
            if is_cargo_config(path) {
                return contains(config_base.as_ref(), own.as_ref()) || config_base == own;
            }
            let under = |directory: &Option<RepoPath>| relative(directory.as_ref(), path).is_some();
            let rust = Path::new(path.as_str())
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"));
            manifests.contains(path)
                || targets.contains(path)
                || read
                    .iter()
                    .any(|input| relative(*input, path).is_some() || *input == Some(path))
                || (rust
                    && ((whole_folder
                        && inferred.contains(own.as_ref(), None, path)
                        && !nested.iter().any(under))
                        || root.members.iter().any(|member| {
                            inferred.contains(
                                member.directory.as_ref(),
                                Some(&member.manifest),
                                path,
                            )
                        })))
        })
        .cloned()
        .collect();
    retain_modules(view, &targets, &mut sources)?;
    Some(sources.into_iter().collect())
}

fn retain_modules(
    view: &RepoView,
    targets: &BTreeSet<&RepoPath>,
    sources: &mut BTreeSet<RepoPath>,
) -> Option<()> {
    let mut walk = ModuleWalk::new(
        sources
            .iter()
            .filter(|path| is_rust(path, targets))
            .map(|path| (path, targets.contains(path), ())),
    );
    while let Some((file, ())) = walk.next() {
        sources.insert(file.path.clone());
        let children = tracked_children(view, &file);
        if children.unresolved {
            return None;
        }
        walk.extend(children.files.into_iter().map(|(child, _)| (child, ())));
    }
    Some(())
}

fn tracked_children(view: &RepoView, file: &ModuleFile) -> ModuleChildren {
    let Some(bytes) = view.files.get(&file.path) else {
        return ModuleChildren::default();
    };
    let text = String::from_utf8_lossy(bytes);
    if text.contains("mod") {
        file.children(&tokens(&text), |base, path| {
            resolve_tracked(view, base, path, || {})
        })
    } else {
        ModuleChildren::default()
    }
}

fn contains(outer: Option<&RepoPath>, inner: Option<&RepoPath>) -> bool {
    inner.is_some_and(|inner| relative(outer, inner).is_some())
}

pub(crate) fn has_doctest_library(root: &RustRoot) -> bool {
    root.members.iter().flat_map(|m| &m.targets).any(|target| {
        target.doctest
            && target
                .kinds
                .iter()
                .any(|kind| matches!(kind, TargetKind::Lib | TargetKind::ProcMacro))
    })
}

#[must_use]
pub fn optional_steps(
    root: &RustRoot,
    sources: &BTreeMap<RepoPath, Vec<u8>>,
    full: bool,
) -> OptionalSteps {
    let mut found = Found::default();
    let rust = target_sources(root);
    let other_kinds = undocumented_sources(root);
    let generates = root
        .members
        .iter()
        .flat_map(|member| &member.targets)
        .flat_map(|target| &target.kinds)
        .any(|kind| matches!(kind, TargetKind::ProcMacro | TargetKind::BuildScript));
    scan_sources(sources, &rust, &other_kinds, &mut found);
    let unseen = generates || !root.external_dependencies.is_empty();
    let doctests = if !has_doctest_library(root) {
        StepNeed::Skip(SkipReason::NoDoctestLibrary)
    } else if full || unseen || found.fenced {
        StepNeed::Run
    } else {
        StepNeed::Skip(SkipReason::NoFencedDocs)
    };
    let docs = if full || unseen || found.docs {
        StepNeed::Run
    } else {
        StepNeed::Skip(SkipReason::NoDocs)
    };
    let doctests_known = has_doctest_library(root) && found.written;
    OptionalSteps {
        doctests,
        doctests_known,
        docs,
    }
}

fn scan_sources(
    sources: &BTreeMap<RepoPath, Vec<u8>>,
    targets: &BTreeSet<&RepoPath>,
    other_kinds: &BTreeSet<&RepoPath>,
    found: &mut Found,
) {
    let mut walk = ModuleWalk::new(
        sources
            .keys()
            .filter(|path| is_rust(path, targets))
            .map(|path| (path, targets.contains(path), !other_kinds.contains(path))),
    );
    for (path, bytes) in sources {
        if !is_rust(path, targets) {
            found.scan_text(&String::from_utf8_lossy(bytes));
        }
    }
    let resolve = |base: &[&str], path: &str| {
        relative_path(base, path, |_| true).filter(|path| sources.contains_key(path))
    };
    while let Some((file, counts)) = walk.next() {
        let text = String::from_utf8_lossy(&sources[&file.path]);
        let tokens = tokens(&text);
        for include in found.scan_rust(&text, &tokens, counts) {
            if let Some(read) = resolve(&directory_of(&file.path), include) {
                found.scan_included(&String::from_utf8_lossy(&sources[&read]));
            }
        }
        let children = file.children(&tokens, resolve);
        walk.extend(
            children
                .files
                .into_iter()
                .map(|(child, certain)| (child, counts && certain)),
        );
        if children.unresolved {
            found.docs = true;
            found.fenced = true;
        }
    }
}

fn documented(kind: TargetKind) -> bool {
    matches!(
        kind,
        TargetKind::Lib | TargetKind::ProcMacro | TargetKind::Bin
    )
}

fn target_sources(root: &RustRoot) -> BTreeSet<&RepoPath> {
    root.members
        .iter()
        .flat_map(|member| &member.targets)
        .filter_map(|target| target.source.as_ref())
        .collect()
}

fn undocumented_sources(root: &RustRoot) -> BTreeSet<&RepoPath> {
    let targets = || root.members.iter().flat_map(|member| &member.targets);
    let doctested = |target: &&Target| {
        target.doctest
            && target
                .kinds
                .iter()
                .any(|kind| matches!(kind, TargetKind::Lib | TargetKind::ProcMacro))
    };
    let counted: BTreeSet<_> = targets()
        .filter(doctested)
        .filter_map(|t| t.source.as_ref())
        .collect();
    targets()
        .filter(|target| !doctested(target))
        .filter_map(|target| target.source.as_ref())
        .filter(|source| !counted.contains(source))
        .collect()
}

fn is_rust(path: &RepoPath, targets: &BTreeSet<&RepoPath>) -> bool {
    targets.contains(path)
        || Path::new(path.as_str())
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
}
