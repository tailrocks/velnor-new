// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::classify::is_prose;
use crate::config::rule_matches;
use crate::select_paths::contains;
use velnor_model::{RepoPath, SelectionReason};

use super::{Graph, Walk, claims};

impl<'a> Graph<'a> {
    pub(super) fn place_patch(&self, path: &'a RepoPath, walk: &mut Walk<'a>) -> bool {
        if self
            .config
            .non_inputs
            .iter()
            .any(|glob| rule_matches(glob, path))
        {
            return false;
        }
        let prose = self.config.default_ignores
            && is_prose(path)
            && !self
                .config
                .inputs
                .iter()
                .any(|input| rule_matches(&input.glob, path));
        if prose {
            return false;
        }
        let mut placed = false;
        for (manifest, node) in &self.nodes {
            let target = self.patch_dependents.contains_key(manifest)
                && if node.root.is_some() {
                    claims(node.directory.as_ref(), node.whole, path)
                } else {
                    contains(node.directory.as_ref(), path)
                };
            if target {
                walk.seed(manifest, SelectionReason::Changed(path.clone()));
                placed = true;
            }
        }
        placed
    }

    pub(super) fn shelters(&self, path: &RepoPath, root: Option<usize>) -> bool {
        let prose = self.config.default_ignores && is_prose(path);
        root.is_some_and(|root| self.roots[root].manifest.parent().is_some())
            || self.nodes.iter().any(|(manifest, node)| {
                let patch_prose = prose
                    && node.root.is_none()
                    && self.patch_dependents.contains_key(*manifest);
                !patch_prose
                    && node.directory.is_some()
                    && contains(node.directory.as_ref(), path)
            })
    }
}
