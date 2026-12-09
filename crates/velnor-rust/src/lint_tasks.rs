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
    edge: Option<&'static str>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    declared: BTreeMap<String, Vec<Declared>>,
    files: BTreeMap<String, Vec<Provider>>,
    folder: Option<FolderFault>,
    gitlinks: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Defect {
    Symlink,
    Submodule,
    Filtered,
    NotExecutable,
}

struct Provider {
    path: RepoPath,
    defect: Option<Defect>,
}

enum FolderFault {
    Link { path: String, kind: &'static str },
    Colon { path: String },
}

const EDGE_KEYS: [&str; 4] = ["file", "depends", "depends_post", "wait_for"];

fn runs_a_task(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Table(entry)) => entry.contains_key("task") || entry.contains_key("tasks"),
        Some(Value::Array(items)) => items.iter().any(|item| runs_a_task(Some(item))),
        _ => false,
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
        edge: EDGE_KEYS
            .into_iter()
            .find(|key| entry.contains_key(*key))
            .or_else(|| runs_a_task(entry.get("run")).then_some("run")),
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
    } else if view.filtered.contains(path) {
        Some(Defect::Filtered)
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

pub(crate) fn on_task_folder_path(path: &RepoPath) -> bool {
    TASK_FOLDERS
        .iter()
        .any(|folder| path.as_str().starts_with(folder) || folder.starts_with(&format!("{path}/")))
}

fn folder_fault(view: &RepoView) -> Option<FolderFault> {
    let links = view
        .symlinks
        .iter()
        .map(|path| (path, "symlink"))
        .chain(view.gitlinks.iter().map(|path| (path, "submodule")));
    for (path, kind) in links {
        if on_task_folder_path(path) {
            return Some(FolderFault::Link {
                path: path.as_str().to_owned(),
                kind,
            });
        }
    }
    view.tracked_paths
        .iter()
        .find(|path| {
            TASK_FOLDERS
                .iter()
                .find_map(|folder| path.as_str().strip_prefix(folder))
                .is_some_and(|rest| rest.contains(':'))
        })
        .map(|path| FolderFault::Colon {
            path: path.as_str().to_owned(),
        })
}

pub(crate) fn catalog(view: &RepoView, tools: &ToolPins) -> Result<Catalog, Reason> {
    let mut declared_tasks: BTreeMap<String, Vec<Declared>> = BTreeMap::new();
    for config in &tools.configs {
        let Some(bytes) = view.files.get(config) else {
            continue;
        };
        if let Some(Value::Table(tasks)) = table(bytes)?.get("tasks") {
            for (name, value) in tasks {
                declared_tasks
                    .entry(name.clone())
                    .or_default()
                    .push(declared(value));
            }
        }
    }
    Ok(Catalog {
        declared: declared_tasks,
        files: providers(view),
        folder: folder_fault(view),
        gitlinks: view
            .gitlinks
            .iter()
            .map(|link| format!("./{link}/"))
            .collect(),
    })
}

pub(crate) fn check(
    catalog: &Catalog,
    tools: &ToolPins,
    task: &str,
    named: &[String],
) -> Result<(), LintFault> {
    let task_name = task.to_owned();
    match &catalog.folder {
        Some(FolderFault::Link { path, kind }) => {
            return Err(LintFault::TaskFolderLink {
                task: task_name,
                path: path.clone(),
                kind,
            });
        }
        Some(FolderFault::Colon { path }) => {
            return Err(LintFault::TaskNameColon {
                task: task_name,
                path: path.clone(),
            });
        }
        None => {}
    }
    let providers = catalog.files.get(task);
    if let (true, Some(provider)) = (
        catalog.declared.contains_key(task),
        providers.and_then(|all| all.first()),
    ) {
        return Err(LintFault::TaskDefinedTwice {
            task: task_name,
            path: provider.path.as_str().to_owned(),
        });
    }
    if let Some(provider) = providers.and_then(|all| all.iter().find(|p| p.defect.is_some())) {
        let path = provider.path.as_str().to_owned();
        return Err(match provider.defect {
            Some(Defect::Symlink) => LintFault::TaskFileSymlink {
                task: task_name,
                path,
            },
            Some(Defect::Submodule) => LintFault::TaskFileSubmodule {
                task: task_name,
                path,
            },
            Some(Defect::Filtered) => LintFault::TaskFileFiltered {
                task: task_name,
                path,
            },
            _ => LintFault::TaskFileNotExecutable {
                task: task_name,
                path,
            },
        });
    }
    if providers.is_none()
        && catalog
            .gitlinks
            .iter()
            .any(|link| task.starts_with(link.as_str()))
    {
        return Err(LintFault::TaskFileSubmodule {
            task: task_name,
            path: task.to_owned(),
        });
    }
    let definitions = catalog.declared.get(task);
    if definitions.is_none() && providers.is_none() {
        return Err(LintFault::TaskMissing(task_name));
    }
    let definitions = definitions.map_or(&[][..], Vec::as_slice);
    if let Some(key) = definitions.iter().find_map(|definition| definition.edge) {
        return Err(LintFault::TaskEdge {
            task: task_name,
            key,
        });
    }
    let allowed: BTreeSet<&str> = named
        .iter()
        .filter_map(|name| match lookup(tools, name) {
            Lookup::One(key) => Some(key),
            _ => None,
        })
        .collect();
    for used in definitions.iter().flat_map(|definition| &definition.tools) {
        let key = match lookup(tools, used) {
            Lookup::One(key) => key,
            _ => used.as_str(),
        };
        if !allowed.contains(key) {
            return Err(LintFault::TaskToolUndeclared {
                task: task_name,
                tool: used.clone(),
            });
        }
    }
    Ok(())
}
