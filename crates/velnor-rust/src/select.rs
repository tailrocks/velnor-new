// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use crate::classify::{Class, classify, generated_workflow};
use crate::config::rule_matches;
use crate::lock_affected::lock_affected;
use crate::manifest_diff::only_dependency_versions_differ;
use crate::roots::CARGO_LOCK;
pub(crate) use crate::select_paths::relative;
use crate::select_paths::{contains, depth};
use velnor_model::{
    AllTrigger, ChangeSet, CompileInputs, InputKey, InputOwner, MemberDependency, PackageName,
    RepoFacts, RepoPath, RustCiConfig, RustRoot, SelectionReason,
};

mod api;
mod patches;
mod walk_impl;
pub use api::{select, unknown_paths, unread_packages};

type Pick<'p> = &'p dyn Fn(&PackageName, &RepoPath) -> bool;

fn walk<'a>(facts: &'a RepoFacts, changes: &'a ChangeSet) -> Walk<'a> {
    let graph = Graph::new(facts, changes);
    let mut walk = Walk {
        triggers: vec![None; facts.rust_roots.len()],
        ..Walk::default()
    };
    for path in &changes.paths {
        graph.place(path, &mut walk);
    }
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
        for dependent in graph.patch_dependents.get(manifest).into_iter().flatten() {
            walk.seed(
                dependent,
                SelectionReason::PossiblePatchDependency(name.clone()),
            );
        }
        for unread in &graph.unread {
            walk.seed(unread, SelectionReason::DependsOn(name.clone()));
        }
    }
    walk.unread = graph.unread;
    walk
}
const OWN_FOLDERS: &[&str] = &["src/", "tests/", "benches/", "examples/"];
const BUILD_SCRIPT: &str = "build.rs";

struct Node<'a> {
    root: Option<usize>,
    name: &'a PackageName,
    directory: Option<RepoPath>,
    whole: bool,
    sources: Vec<&'a RepoPath>,
}

pub(crate) fn claims(directory: Option<&RepoPath>, whole: bool, path: &RepoPath) -> bool {
    relative(directory, path).is_some_and(|rest| {
        whole || rest == BUILD_SCRIPT || OWN_FOLDERS.iter().any(|folder| rest.starts_with(folder))
    })
}

struct Graph<'a> {
    roots: &'a [RustRoot],
    changes: &'a ChangeSet,
    config: &'a RustCiConfig,
    inputs: &'a CompileInputs,
    nodes: BTreeMap<&'a RepoPath, Node<'a>>,
    dependents: BTreeMap<&'a RepoPath, Vec<&'a RepoPath>>,
    patch_dependents: BTreeMap<&'a RepoPath, Vec<&'a RepoPath>>,
    unowned_patches: BTreeSet<&'a RepoPath>,
    unread: BTreeSet<&'a RepoPath>,
}

#[derive(Default)]
struct Walk<'a> {
    triggers: Vec<Option<AllTrigger>>,
    reasons: BTreeMap<&'a RepoPath, SelectionReason>,
    reached: BTreeSet<&'a RepoPath>,
    queue: Vec<&'a RepoPath>,
    unknown: BTreeSet<&'a RepoPath>,
    unread: BTreeSet<&'a RepoPath>,
}

impl<'a> Graph<'a> {
    fn new(facts: &'a RepoFacts, changes: &'a ChangeSet) -> Self {
        let roots = &facts.rust_roots;
        let mut graph = Self {
            roots,
            changes,
            config: &facts.config,
            inputs: &facts.compile_inputs,
            nodes: BTreeMap::new(),
            dependents: BTreeMap::new(),
            patch_dependents: BTreeMap::new(),
            unowned_patches: facts.unowned.keys().copied().collect(),
            unread: BTreeSet::new(),
        };
        for (index, root) in roots.iter().enumerate() {
            for member in &root.members {
                graph.nodes.insert(
                    &member.manifest,
                    Node {
                        root: Some(index),
                        name: &member.name,
                        directory: member.directory.clone(),
                        whole: member.manifest != root.manifest,
                        sources: member
                            .targets
                            .iter()
                            .filter_map(|target| target.source.as_ref())
                            .collect(),
                    },
                );
            }
        }
        for member in roots.iter().flat_map(|root| &root.members) {
            for dependency in &member.dependencies {
                graph.depend(&member.manifest, dependency);
            }
        }
        for (manifest, package) in &facts.unowned {
            graph.nodes.entry(manifest).or_insert(Node {
                root: None,
                name: &package.name,
                directory: manifest.parent(),
                whole: true,
                sources: Vec::new(),
            });
            for dependency in &package.dependencies {
                graph.depend(manifest, dependency);
            }
        }
        for (root_manifest, patches) in &facts.local_patches {
            for (manifest, patch) in &patches.targets {
                let consumers = patch.possible_consumers.as_ref().map_or_else(
                    || {
                        roots
                            .iter()
                            .find(|root| root.manifest == *root_manifest)
                            .into_iter()
                            .flat_map(|root| root.members.iter().map(|member| &member.manifest))
                            .collect::<Vec<_>>()
                    },
                    |consumers| consumers.iter().collect(),
                );
                graph.nodes.entry(manifest).or_insert(Node {
                    root: None,
                    name: &patch.name,
                    directory: manifest.parent(),
                    whole: true,
                    sources: Vec::new(),
                });
                graph
                    .patch_dependents
                    .entry(manifest)
                    .or_default()
                    .extend(consumers.iter().copied());
            }
        }
        graph.unread = graph
            .nodes
            .iter()
            .filter(|(manifest, node)| {
                let patched = facts
                    .local_patches
                    .values()
                    .any(|patches| patches.targets.contains_key(*manifest));
                node.root.is_none()
                    && facts
                        .unowned
                        .get(*manifest)
                        .map_or(!patched, |package| package.unread.is_some())
            })
            .map(|(manifest, _)| *manifest)
            .collect();
        graph
    }

    fn depend(&mut self, dependent: &'a RepoPath, dependency: &'a MemberDependency) {
        self.dependents
            .entry(&dependency.manifest)
            .or_default()
            .push(dependent);
        self.nodes.entry(&dependency.manifest).or_insert(Node {
            root: None,
            name: &dependency.name,
            directory: dependency.manifest.parent(),
            whole: true,
            sources: Vec::new(),
        });
    }

    fn place(&self, path: &'a RepoPath, walk: &mut Walk<'a>) {
        let text = path.as_str();
        let locked: Vec<&InputOwner> = text
            .match_indices('/')
            .map(|(at, _)| &text[..at])
            .chain([text])
            .filter_map(|prefix| self.inputs.get(&InputKey::at(prefix)?))
            .flatten()
            .collect();
        let everywhere = self.inputs.get(&InputKey::Everything).into_iter().flatten();
        let listed: Vec<&InputOwner> = locked.iter().copied().chain(everywhere).collect();
        let input = SelectionReason::Input(path.clone());
        self.seed_where(
            &|name, manifest| listed.iter().any(|o| o.is(name, manifest)),
            &input,
            walk,
        );
        let unresolved = self.inputs.get(&InputKey::Unresolved);
        self.seed_where(
            &|name, manifest| {
                unresolved.is_some_and(|owners| owners.iter().any(|o| o.is(name, manifest)))
            },
            &SelectionReason::UnresolvedInclude,
            walk,
        );
        let patch_target = self.place_patch(path, walk);
        if self.place_lock(path, walk) {
            return;
        }
        let root = self
            .roots
            .iter()
            .enumerate()
            .filter(|(_, root)| contains(root.manifest.parent().as_ref(), path))
            .max_by_key(|(_, root)| depth(root.manifest.parent().as_ref()))
            .map(|(index, _)| index);
        let in_root = |node: &Node<'a>| root.is_some() && node.root == root;
        let claimed = self
            .nodes
            .iter()
            .filter(|(_, node)| in_root(node) && claims(node.directory.as_ref(), node.whole, path))
            .max_by_key(|(_, node)| depth(node.directory.as_ref()))
            .map(|(manifest, _)| *manifest);
        let sourced: Vec<&RepoPath> = self
            .nodes
            .iter()
            .filter(|(_, node)| in_root(node) && node.sources.contains(&path))
            .map(|(manifest, _)| *manifest)
            .collect();
        let owners: Vec<&RepoPath> = claimed.into_iter().chain(sourced).collect();
        let shared: Vec<&RepoPath> = self
            .nodes
            .iter()
            .filter(|(_, node)| {
                node.root.is_some() && node.root != root && node.sources.contains(&path)
            })
            .map(|(manifest, _)| *manifest)
            .collect();
        for manifest in owners.iter().chain(&shared) {
            walk.seed(manifest, SelectionReason::Changed(path.clone()));
        }
        let inside = self
            .nodes
            .values()
            .any(|node| node.directory.is_some() && contains(node.directory.as_ref(), path));
        if claimed.is_some() || (inside && !(owners.is_empty() && shared.is_empty())) {
            return;
        }
        let is_root_manifest = self.roots.iter().any(|root| root.manifest == *path);
        if is_root_manifest && self.only_dependency_versions_differ(path) {
            return;
        }
        match classify(
            self.config,
            path,
            is_root_manifest,
            self.shelters(path, root),
            generated_workflow(self.changes, path),
        ) {
            Class::Nothing => {}
            Class::Packages(names) => {
                self.seed_where(&|name, _| names.contains(&name), &input, walk);
            }
            Class::Global(trigger) => walk.trigger(&trigger),
            Class::Unknown if !locked.is_empty() => {}
            Class::Unknown
                if patch_target
                    && root.is_none()
                    && self.patch_dependents.iter().any(|(manifest, dependents)| {
                        self.unowned_patches.contains(manifest)
                            && self.nodes.get(manifest).is_some_and(|node| {
                                contains(node.directory.as_ref(), path)
                            })
                            && dependents.iter().any(|dependent| {
                                self.nodes
                                    .get(dependent)
                                    .is_some_and(|node| node.root == root)
                            })
                    }) => {}
            Class::Unknown => {
                walk.unknown.insert(path);
                walk.trigger(&AllTrigger::UnknownPath(path.clone()));
            }
        }
    }

    fn ruled_by_user(&self, path: &RepoPath) -> bool {
        self.config
            .non_inputs
            .iter()
            .any(|glob| rule_matches(glob, path))
            || self
                .config
                .inputs
                .iter()
                .any(|input| rule_matches(&input.glob, path))
    }

    fn place_lock(&self, path: &RepoPath, walk: &mut Walk<'a>) -> bool {
        if self.ruled_by_user(path) {
            return false;
        }
        let Some(root) = self
            .roots
            .iter()
            .find(|root| root.manifest.sibling(&CARGO_LOCK) == *path)
        else {
            return false;
        };
        let names: Vec<PackageName> = root
            .members
            .iter()
            .map(|member| member.name.clone())
            .collect();
        let edited: BTreeSet<PackageName> = root
            .members
            .iter()
            .filter(|member| {
                member.manifest != root.manifest && self.changes.paths.contains(&member.manifest)
            })
            .map(|member| member.name.clone())
            .collect();
        let affected = match (
            self.changes.base_files.get(path),
            self.changes.head_files.get(path),
        ) {
            (Some(base), Some(head)) => lock_affected(base, head, &names, &edited).ok(),
            _ => None,
        };
        match affected {
            Some(affected) => {
                for member in &root.members {
                    if let Some(dependency) = affected.get(&member.name) {
                        walk.seed(&member.manifest, SelectionReason::Lock(dependency.clone()));
                    }
                }
            }
            None => walk.trigger(&AllTrigger::WorkspaceManifest),
        }
        true
    }

    fn only_dependency_versions_differ(&self, manifest: &RepoPath) -> bool {
        let lock = manifest.sibling(&CARGO_LOCK);
        !self.ruled_by_user(manifest)
            && !self.ruled_by_user(&lock)
            && self.changes.paths.contains(&lock)
            && matches!(
                (self.changes.base_files.get(manifest), self.changes.head_files.get(manifest)),
                (Some(base), Some(head)) if only_dependency_versions_differ(base, head)
            )
    }

    fn seed_where(&self, pick: Pick<'_>, reason: &SelectionReason, walk: &mut Walk<'a>) {
        for (manifest, node) in &self.nodes {
            if node.root.is_some() && pick(node.name, manifest) {
                walk.seed(manifest, reason.clone());
            }
        }
    }
}
