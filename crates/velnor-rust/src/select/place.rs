// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::classify::{Class, classify, generated_workflow};
use crate::select_paths::{contains, depth};
use velnor_model::{AllTrigger, InputKey, InputOwner, RepoPath, SelectionReason};

use super::{Graph, Walk, claims};

#[derive(Clone, Copy)]
struct Classification<'a, 'b> {
    path: &'a RepoPath,
    input: &'b SelectionReason,
    locked: &'b [&'b InputOwner],
    listed: &'b [&'b InputOwner],
    root: Option<usize>,
    patch_target: bool,
}

impl<'a> Graph<'a> {
    pub(super) fn place(&self, path: &'a RepoPath, walk: &mut Walk<'a>) {
        let configured_check = self
            .config
            .check_configurations
            .iter()
            .any(|check| check.file().as_ref() == Some(path));
        if configured_check {
            walk.unknown.insert(path);
            walk.trigger(&AllTrigger::UnknownPath(path.clone()));
        }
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
        let in_root = |node: &super::Node<'a>| root.is_some() && node.root == root;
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
        if configured_check {
            let mut config_without_check = self.config.clone();
            config_without_check.check_configurations.clear();
            if let Class::Packages(names) = classify(
                &config_without_check,
                path,
                self.roots.iter().any(|root| root.manifest == *path),
                self.shelters(path, root),
                generated_workflow(self.changes, path),
            ) {
                self.seed_where(&|name, _| names.contains(&name), &input, walk);
            }
            return;
        }
        self.classify_path(
            &Classification {
                path,
                input: &input,
                locked: &locked,
                listed: &listed,
                root,
                patch_target,
            },
            walk,
            self.config,
        );
    }

    fn classify_path(
        &self,
        classification: &Classification<'a, '_>,
        walk: &mut Walk<'a>,
        config: &velnor_model::RustCiConfig,
    ) {
        let Classification {
            path,
            input,
            locked,
            listed,
            root,
            patch_target,
        } = *classification;
        let is_root_manifest = self.roots.iter().any(|root| root.manifest == *path);
        if is_root_manifest && self.only_dependency_versions_differ(path) {
            return;
        }
        match classify(
            config,
            path,
            is_root_manifest,
            self.shelters(path, root),
            generated_workflow(self.changes, path),
        ) {
            Class::Nothing => {}
            Class::Packages(names) => {
                self.seed_where(&|name, _| names.contains(&name), input, walk);
            }
            Class::Global(trigger) => walk.trigger(&trigger),
            Class::Unknown if !locked.is_empty() => {}
            Class::Unknown
                if patch_target
                    && listed.is_empty()
                    && self.is_unowned_nested_patch_path(path, root) => {}
            Class::Unknown => {
                walk.unknown.insert(path);
                walk.trigger(&AllTrigger::UnknownPath(path.clone()));
            }
        }
    }

    fn is_unowned_nested_patch_path(&self, path: &RepoPath, root: Option<usize>) -> bool {
        let Some(owner_root) = root else {
            return false;
        };
        self.patch_dependents.iter().any(|(manifest, dependents)| {
            self.nodes.get(manifest).is_some_and(|patch| {
                contains(patch.directory.as_ref(), path)
                    && (*manifest == path || claims(patch.directory.as_ref(), false, path))
                    && self.roots.iter().enumerate().any(|(index, nested)| {
                        index != owner_root
                            && contains(patch.directory.as_ref(), &nested.manifest)
                            && !contains(nested.manifest.parent().as_ref(), path)
                    })
            }) && dependents.iter().any(|dependent| {
                self.nodes
                    .get(dependent)
                    .is_some_and(|node| node.root == root)
            })
        })
    }
}
