// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use toml::Value;
use velnor_model::{RepoPath, RepoView, ToolPins};

use crate::error::Reason;
use crate::lint_error::LintFault;
use crate::lint_tools::{Lookup, lookup};
use crate::toml_file::table;

pub(crate) const TASK_FOLDERS: &[&str] = &[
    "mise-tasks/",
    ".mise-tasks/",
    "mise/tasks/",
    ".mise/tasks/",
    ".config/mise/tasks/",
];

#[derive(Default)]
struct Declared {
    tools: Vec<String>,
    depends: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    declared: BTreeMap<String, Declared>,
    files: BTreeMap<String, Vec<Provider>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Defect {
    Symlink,
    Submodule,
    NotExecutable,
}

struct Provider {
    path: RepoPath,
    defect: Option<Defect>,
}

fn words(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => text
            .split_whitespace()
            .next()
            .map(str::to_owned)
            .into_iter()
            .collect(),
        Some(Value::Array(items)) => items.iter().flat_map(|item| words(Some(item))).collect(),
        Some(Value::Table(entry)) => words(entry.get("task")),
        _ => Vec::new(),
    }
}

fn declared(value: &Value) -> Declared {
    let Some(entry) = value.as_table() else {
        return Declared::default();
    };
    Declared {
        tools: entry
            .get("tools")
            .and_then(Value::as_table)
            .map_or_default(|tools| tools.keys().cloned().collect()),
        depends: ["depends", "depends_post"]
            .iter()
            .flat_map(|key| words(entry.get(*key)))
            .collect(),
    }
}

fn defect(view: &RepoView, path: &RepoPath) -> Option<Defect> {
    if view.symlinks.contains(path) {
        Some(Defect::Symlink)
    } else if view.gitlinks.iter().any(|link| {
        path == link
            || path
                .as_str()
                .strip_prefix(link.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }) {
        Some(Defect::Submodule)
    } else if !view.executables.contains(path) {
        Some(Defect::NotExecutable)
    } else {
        None
    }
}

fn providers(view: &RepoView) -> BTreeMap<String, Vec<Provider>> {
    let mut names: BTreeMap<String, Vec<Provider>> = BTreeMap::new();
    for path in &view.tracked_paths {
        let defect = defect(view, path);
        for name in task_names(path) {
            names.entry(name).or_default().push(Provider {
                path: path.clone(),
                defect,
            });
        }
    }
    names
}

pub(crate) fn runs_as(task: &str, path: &RepoPath) -> bool {
    task_names(path).iter().any(|name| name == task)
}

pub(crate) fn task_names(path: &RepoPath) -> Vec<String> {
    let explicit = format!("./{}", path.as_str());
    let Some(rest) = TASK_FOLDERS
        .iter()
        .find_map(|folder| path.as_str().strip_prefix(folder))
    else {
        return vec![explicit];
    };
    let bare = rest
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty() && !stem.ends_with('/'))
        .map(|(stem, _)| stem.replace('/', ":"));
    std::iter::once(rest.replace('/', ":"))
        .chain(bare)
        .chain(std::iter::once(explicit))
        .collect()
}

pub(crate) fn catalog(view: &RepoView, tools: &ToolPins) -> Result<Catalog, Reason> {
    let mut declared_tasks = BTreeMap::new();
    for config in &tools.configs {
        let Some(bytes) = view.files.get(config) else {
            continue;
        };
        if let Some(Value::Table(tasks)) = table(bytes)?.get("tasks") {
            declared_tasks.extend(
                tasks
                    .iter()
                    .map(|(name, value)| (name.clone(), declared(value))),
            );
        }
    }
    Ok(Catalog {
        declared: declared_tasks,
        files: providers(view),
    })
}

fn reached<'a>(catalog: &'a Catalog, start: &str) -> Vec<&'a str> {
    let mut seen: Vec<&str> = Vec::new();
    let mut queue = vec![start];
    while let Some(name) = queue.pop() {
        let Some((key, task)) = catalog.declared.get_key_value(name) else {
            continue;
        };
        if seen.contains(&key.as_str()) {
            continue;
        }
        seen.push(key);
        for dependency in &task.depends {
            match dependency.strip_suffix('*') {
                Some(prefix) => queue.extend(
                    catalog
                        .declared
                        .keys()
                        .map(String::as_str)
                        .filter(|name| name.starts_with(prefix)),
                ),
                None => queue.push(dependency),
            }
        }
    }
    seen
}

pub(crate) fn check(
    catalog: &Catalog,
    tools: &ToolPins,
    task: &str,
    named: &[String],
) -> Result<(), LintFault> {
    let providers = catalog.files.get(task);
    if let Some(provider) = providers.and_then(|all| all.iter().find(|p| p.defect.is_some())) {
        let (task, path) = (task.to_owned(), provider.path.as_str().to_owned());
        return Err(match provider.defect {
            Some(Defect::Symlink) => LintFault::TaskFileSymlink { task, path },
            Some(Defect::Submodule) => LintFault::TaskFileSubmodule { task, path },
            _ => LintFault::TaskFileNotExecutable { task, path },
        });
    }
    if !catalog.declared.contains_key(task) && providers.is_none() {
        return Err(LintFault::TaskMissing(task.to_owned()));
    }
    let allowed: BTreeSet<&str> = named
        .iter()
        .filter_map(|name| match lookup(tools, name) {
            Lookup::One(key) => Some(key),
            _ => None,
        })
        .collect();
    for name in reached(catalog, task) {
        for used in &catalog.declared[name].tools {
            let key = match lookup(tools, used) {
                Lookup::One(key) => key,
                _ => used.as_str(),
            };
            if !allowed.contains(key) {
                return Err(LintFault::TaskToolUndeclared {
                    task: task.to_owned(),
                    tool: used.clone(),
                });
            }
        }
    }
    Ok(())
}
