// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{GIT_DIRECTORY, LEFT_OUT_TREES, WORKTREES};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Context {
    Outside,
    Index,
    Repository,
    Declared,
    Refs,
    Prunable,
    Worktrees,
    Admin,
}

impl Context {
    pub(super) fn entering(
        self,
        name: &str,
        exact_refs: bool,
        parent_is_git_directory: bool,
        databases: bool,
    ) -> Self {
        if self == Self::Worktrees {
            Self::Admin
        } else if databases || name == GIT_DIRECTORY {
            Self::Declared
        } else if parent_is_git_directory && name == WORKTREES {
            Self::Worktrees
        } else if parent_is_git_directory && exact_refs {
            Self::Refs
        } else if parent_is_git_directory && LEFT_OUT_TREES.contains(&name) {
            Self::Prunable
        } else {
            self
        }
    }

    pub(super) fn git(self) -> bool {
        !matches!(self, Self::Outside | Self::Index)
    }

    pub(super) fn names_refs(self) -> bool {
        self == Self::Refs
    }
}
