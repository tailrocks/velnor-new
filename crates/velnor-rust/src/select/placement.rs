// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{AllTrigger, InputKey, RepoPath, SelectionReason};

use crate::config::rule_matches;

use super::{Graph, Walk, claims, contains, depth};

impl<'a> Graph<'a> {
    pub(super) fn place_local(&self, path: &RepoPath, walk: &mut Walk<'a>) -> bool {
        let mut local_changed = false;
        let local_read = InputKey::Path(path.clone());
        for (manifest, reads) in self.local_inputs {
            let node = &self.nodes[manifest];
            let directory = node.directory.as_ref();
            let nested_owner = self.nodes.values().any(|other| {
                other.root.is_some()
                    && depth(other.directory.as_ref()) > depth(directory)
                    && contains(other.directory.as_ref(), path)
            });
            if manifest == path
                || (!nested_owner && claims(directory, node.whole && directory.is_some(), path))
                || reads.contains(&local_read)
            {
                walk.seed(manifest, SelectionReason::Changed(path.clone()));
                local_changed = true;
            }
        }
        local_changed
    }

    pub(super) fn place_check_configuration(
        &self,
        path: &'a RepoPath,
        walk: &mut Walk<'a>,
    ) -> bool {
        let check_owned = self
            .config
            .check_configurations
            .iter()
            .any(|check| check.file().as_ref() == Some(path));
        if check_owned
            && !self
                .config
                .non_inputs
                .iter()
                .any(|glob| rule_matches(glob, path))
        {
            walk.unknown.insert(path);
            walk.trigger(&AllTrigger::UnknownPath(path.clone()));
        }
        check_owned
    }
}
