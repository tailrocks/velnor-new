// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{LintKind, RepoPath, RepoView};

use crate::config::CONFIG_PATH;
use crate::detect::config;
use crate::error::{DetectError, Reason};
use crate::lint_error::LintFault;
use crate::lint_tasks::runs_as;

const KEYS: [&str; 3] = ["depends", "tools", "extends"];
const ESCAPE: &str = "a backslash escape";

fn marker_rest(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = ["#", "//", "::", "--"]
        .into_iter()
        .find_map(|prefix| line.strip_prefix(prefix))?
        .trim_start();
    let line = line.strip_prefix('[').unwrap_or(line);
    let line = line.strip_prefix("MISE")?;
    let line = line.strip_prefix(']').unwrap_or(line);
    (line.is_empty() || line.starts_with([' ', '\t'])).then_some(line)
}

pub(crate) fn defining_key(bytes: &[u8]) -> Option<&'static str> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    text.lines().filter_map(marker_rest).find_map(|rest| {
        if rest.contains('\\') {
            Some(ESCAPE)
        } else {
            KEYS.into_iter().find(|key| rest.contains(key))
        }
    })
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
    Ok(view
        .tracked_paths
        .iter()
        .filter(|path| tasks.iter().any(|task| runs_as(task, path)))
        .filter(|path| {
            view.executables.contains(path)
                && !view.symlinks.contains(path)
                && !view.gitlinks.contains(path)
                && !view.filtered.contains(path)
                && !view.files.contains_key(path)
        })
        .cloned()
        .collect())
}

pub fn load_task_files<E>(
    view: &mut RepoView,
    mut read: impl FnMut(&RepoPath) -> Result<Option<Vec<u8>>, E>,
    invalid: impl Fn(DetectError) -> E,
) -> Result<(), E> {
    for path in wanted(view).map_err(&invalid)? {
        match read(&path)? {
            Some(bytes) => {
                view.files.insert(path, bytes);
            }
            None => {
                return Err(invalid(DetectError::invalid(
                    &CONFIG_PATH,
                    Reason::Lint(LintFault::TaskFileUnread(path.as_str().to_owned())),
                )));
            }
        }
    }
    Ok(())
}
