// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path};

use velnor_model::RepoPath;

use crate::error::{NestedTargetDirFault, Reason};

pub(super) fn parse(values: Vec<String>) -> Result<Vec<RepoPath>, Reason> {
    let mut paths = Vec::new();
    for value in values {
        let invalid = |fault| Reason::InvalidNestedTargetDir {
            value: value.clone(),
            fault,
        };
        let path = Path::new(&value);
        if path.is_absolute() || drive_prefix(&value) {
            return Err(invalid(NestedTargetDirFault::Absolute));
        }
        if path.components().any(|part| part == Component::ParentDir) {
            return Err(invalid(NestedTargetDirFault::ParentTraversal));
        }
        if value.is_empty() || value == "." {
            return Err(invalid(NestedTargetDirFault::TargetRoot));
        }
        let path = RepoPath::new(value.clone())
            .map_err(|_| invalid(NestedTargetDirFault::NotNormalized))?;
        if value.split('/').count() < 2 {
            return Err(invalid(NestedTargetDirFault::SingleComponent));
        }
        if profile_path(&value) {
            return Err(invalid(NestedTargetDirFault::Profile));
        }
        if paths.contains(&path) {
            return Err(invalid(NestedTargetDirFault::Duplicate));
        }
        paths.push(path);
    }
    Ok(paths)
}

fn drive_prefix(value: &str) -> bool {
    value.as_bytes().get(1) == Some(&b':')
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
}

fn profile_path(value: &str) -> bool {
    let parts: Vec<&str> = value.split('/').collect();
    matches!(parts.first().copied(), Some("debug" | "release"))
        || (parts.len() == 2 && parts[0].contains('-') && matches!(parts[1], "debug" | "release"))
}
