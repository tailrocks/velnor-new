// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use toml::Value;
use velnor_model::{RepoPath, RepoView, ToolPins};

use crate::error::Reason;
use crate::lint_task_calls::{Declared, declared};
use crate::toml_file::table;

pub(crate) const TASK_FOLDERS: &[&str] = &[
    "mise-tasks/",
    ".mise-tasks/",
    "mise/tasks/",
    ".mise/tasks/",
    ".config/mise/tasks/",
];

#[derive(Default)]
pub(crate) struct Catalog {
    pub(crate) declared: BTreeMap<String, Vec<Declared>>,
    pub(crate) files: BTreeMap<String, Vec<Provider>>,
    pub(crate) links: Vec<FolderLink>,
    pub(crate) gitlinks: Vec<String>,
    pub(crate) toml_files: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Defect {
    Symlink,
    Submodule,
    Filtered,
    NotExecutable,
}

pub(crate) struct Provider {
    pub(crate) path: RepoPath,
    pub(crate) defect: Option<Defect>,
    pub(crate) skipped: bool,
}

pub(crate) struct FolderLink {
    pub(crate) path: String,
    pub(crate) kind: &'static str,
}

impl FolderLink {
    pub(crate) fn can_provide(&self, task: &str) -> bool {
        if task.starts_with("./") {
            return false;
        }
        match folder_rest(&self.path) {
            Some(rest) => task.starts_with(&format!("{}:", rest.replace('/', ":"))),
            None => true,
        }
    }
}

fn folder_rest(path: &str) -> Option<&str> {
    TASK_FOLDERS
        .iter()
        .find_map(|folder| path.strip_prefix(folder))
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

fn is_toml(rest: &str) -> bool {
    std::path::Path::new(rest)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
}

fn providers(view: &RepoView) -> (BTreeMap<String, Vec<Provider>>, Vec<String>) {
    let mut by_name: BTreeMap<String, Vec<Provider>> = BTreeMap::new();
    let mut tomls = Vec::new();
    for path in &view.tracked_paths {
        let defect = defect(view, path);
        let executable = view.executables.contains(path);
        let names = if folder_rest(path.as_str()).is_some_and(is_toml) {
            tomls.push(path.as_str().to_owned());
            vec![format!("./{path}")]
        } else {
            task_names(path)
        };
        for name in names {
            let explicit = name.starts_with("./");
            by_name.entry(name).or_default().push(Provider {
                path: path.clone(),
                defect: defect.or((explicit && !executable).then_some(Defect::NotExecutable)),
                skipped: !explicit && !executable,
            });
        }
    }
    (by_name, tomls)
}

pub(crate) fn runs_as(task: &str, path: &RepoPath) -> bool {
    task_names(path).iter().any(|name| name == task)
}

pub(crate) fn task_names(path: &RepoPath) -> Vec<String> {
    let explicit = format!("./{}", path.as_str());
    let Some(rest) = folder_rest(path.as_str()) else {
        return vec![explicit];
    };
    let bare = rest
        .rsplit_once('.')
        .filter(|(stem, _)| !stem.is_empty() && !stem.ends_with('/'))
        .map(|(stem, _)| stem.replace('/', ":"));
    let default_of = rest
        .rsplit_once('/')
        .filter(|(_, last)| last.rsplit_once('.').map_or(*last, |(stem, _)| stem) == "_default")
        .map(|(parent, _)| parent.replace('/', ":"));
    std::iter::once(rest.replace('/', ":"))
        .chain(bare)
        .chain(default_of)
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
        let parsed = table(bytes)?;
        if let Some(Value::Table(tasks)) = parsed.get("tasks") {
            for (name, value) in tasks {
                declared_tasks
                    .entry(name.clone())
                    .or_default()
                    .push(declared(value));
            }
        }
    }
    let (files, toml_files) = providers(view);
    Ok(Catalog {
        declared: declared_tasks,
        files,
        links: folder_links(view),
        gitlinks: view
            .gitlinks
            .iter()
            .map(|link| format!("./{link}/"))
            .collect(),
        toml_files,
    })
}
