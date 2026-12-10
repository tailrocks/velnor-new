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
    file: bool,
    calls: Vec<(&'static str, String)>,
}

#[derive(Default)]
pub(crate) struct Catalog {
    declared: BTreeMap<String, Vec<Declared>>,
    files: BTreeMap<String, Vec<Provider>>,
    links: Vec<FolderLink>,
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
    skipped: bool,
}

struct FolderLink {
    path: String,
    kind: &'static str,
}

impl FolderLink {
    fn can_provide(&self, task: &str) -> bool {
        if task.starts_with("./") {
            return false;
        }
        match TASK_FOLDERS
            .iter()
            .find_map(|folder| self.path.strip_prefix(folder))
        {
            Some(rest) => task.starts_with(&format!("{}:", rest.replace('/', ":"))),
            None => true,
        }
    }
}

const CALL_KEYS: [&str; 2] = ["depends", "depends_post"];

fn names(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::String(text)) => text
            .split_whitespace()
            .next()
            .map(str::to_owned)
            .into_iter()
            .collect(),
        Some(Value::Array(items)) => items.iter().flat_map(|item| names(Some(item))).collect(),
        Some(Value::Table(entry)) => names(entry.get("task"))
            .into_iter()
            .chain(names(entry.get("tasks")))
            .collect(),
        _ => Vec::new(),
    }
}

fn run_calls(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Table(_)) => names(value),
        Some(Value::Array(items)) => items
            .iter()
            .flat_map(|item| run_calls(Some(item)))
            .collect(),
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
        file: entry.contains_key("file"),
        calls: CALL_KEYS
            .into_iter()
            .flat_map(|key| {
                names(entry.get(key))
                    .into_iter()
                    .map(move |name| (key, name))
            })
            .chain(
                run_calls(entry.get("run"))
                    .into_iter()
                    .map(|name| ("run", name)),
            )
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
    } else if view.filtered.contains(path) {
        Some(Defect::Filtered)
    } else {
        None
    }
}

fn providers(view: &RepoView) -> BTreeMap<String, Vec<Provider>> {
    let mut by_name: BTreeMap<String, Vec<Provider>> = BTreeMap::new();
    for path in &view.tracked_paths {
        let defect = defect(view, path);
        let executable = view.executables.contains(path);
        for name in task_names(path) {
            let explicit = name.starts_with("./");
            by_name.entry(name).or_default().push(Provider {
                path: path.clone(),
                defect: defect.or((explicit && !executable).then_some(Defect::NotExecutable)),
                skipped: !explicit && !executable,
            });
        }
    }
    by_name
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

fn folder_links(view: &RepoView) -> Vec<FolderLink> {
    view.symlinks
        .iter()
        .map(|path| (path, "symlink"))
        .chain(view.gitlinks.iter().map(|path| (path, "submodule")))
        .filter(|(path, _)| on_task_folder_path(path))
        .map(|(path, kind)| FolderLink {
            path: path.as_str().to_owned(),
            kind,
        })
        .collect()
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
        links: folder_links(view),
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
    if let Some(link) = catalog.links.iter().find(|link| link.can_provide(task)) {
        return Err(LintFault::TaskFolderLink {
            task: task_name,
            path: link.path.clone(),
            kind: link.kind,
        });
    }
    let providers = catalog.files.get(task);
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
    if let (true, Some(provider)) = (
        catalog.declared.contains_key(task),
        providers.and_then(|all| all.iter().find(|p| !p.skipped)),
    ) {
        return Err(LintFault::TaskDefinedTwice {
            task: task_name,
            path: provider.path.as_str().to_owned(),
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
    if !catalog.declared.contains_key(task) && providers.is_none() {
        return Err(LintFault::TaskMissing(task_name));
    }
    let allowed: BTreeSet<&str> = named
        .iter()
        .filter_map(|name| match lookup(tools, name) {
            Lookup::One(key) => Some(key),
            _ => None,
        })
        .collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut queue = vec![task];
    while let Some(name) = queue.pop() {
        if !seen.insert(name) {
            continue;
        }
        for definition in catalog.declared.get(name).into_iter().flatten() {
            if definition.file {
                return Err(LintFault::TaskEdge {
                    task: task_name,
                    key: "file",
                    target: None,
                });
            }
            for used in &definition.tools {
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
            for (key, target) in &definition.calls {
                follow(catalog, target, &mut queue).map_err(|target| LintFault::TaskEdge {
                    task: task_name.clone(),
                    key,
                    target: Some(target),
                })?;
            }
        }
    }
    Ok(())
}

fn follow<'a>(
    catalog: &'a Catalog,
    target: &'a str,
    queue: &mut Vec<&'a str>,
) -> Result<(), String> {
    if let Some(prefix) = target.strip_suffix('*') {
        if catalog.files.keys().any(|name| name.starts_with(prefix)) {
            return Err(target.to_owned());
        }
        queue.extend(
            catalog
                .declared
                .keys()
                .map(String::as_str)
                .filter(|name| name.starts_with(prefix)),
        );
    } else {
        if catalog.files.contains_key(target) || !catalog.declared.contains_key(target) {
            return Err(target.to_owned());
        }
        queue.push(target);
    }
    Ok(())
}
