// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{LintKind, RepoPath, RepoView};

use crate::detect::config;
use crate::error::DetectError;
use crate::lint_tasks::folder_rest;

const KEYS: [&str; 3] = ["depends", "tools", "extends"];

fn marker_rest(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line
        .strip_prefix('#')
        .or_else(|| line.strip_prefix("//"))?
        .trim_start();
    let line = line.strip_prefix('[').unwrap_or(line);
    let line = line.strip_prefix("MISE")?;
    let line = line.strip_prefix(']').unwrap_or(line);
    (line.is_empty() || line.starts_with([' ', '\t'])).then_some(line)
}

pub(crate) fn defining_key(bytes: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .filter_map(marker_rest)
        .find_map(|rest| KEYS.into_iter().find(|key| rest.contains(key)))
}

fn wanted(view: &RepoView) -> Result<BTreeSet<RepoPath>, DetectError> {
    let tasks: Vec<String> = config(view)?
        .lint
        .iter()
        .filter_map(|job| match &job.kind {
            LintKind::MiseTask { task, .. } => Some(task.clone()),
            _ => None,
        })
        .collect();
    if tasks.is_empty() {
        return Ok(BTreeSet::new());
    }
    let explicit = tasks
        .iter()
        .filter_map(|task| task.strip_prefix("./"))
        .filter_map(|path| RepoPath::new(path).ok());
    Ok(view
        .tracked_paths
        .iter()
        .filter(|path| folder_rest(path.as_str()).is_some())
        .cloned()
        .chain(explicit)
        .filter(|path| {
            view.tracked_paths.contains(path)
                && view.executables.contains(path)
                && !view.symlinks.contains(path)
                && !view.gitlinks.contains(path)
                && !view.filtered.contains(path)
                && !view.files.contains_key(path)
        })
        .collect())
}

pub fn load_task_files<E>(
    view: &mut RepoView,
    mut read: impl FnMut(&RepoPath) -> Result<Option<Vec<u8>>, E>,
    invalid: impl FnOnce(DetectError) -> E,
) -> Result<(), E> {
    for path in wanted(view).map_err(invalid)? {
        if let Some(bytes) = read(&path)? {
            view.files.insert(path, bytes);
        }
    }
    Ok(())
}
