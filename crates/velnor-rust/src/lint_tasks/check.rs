// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::ToolPins;

use super::calls::{Call, Declared};
use crate::lint_error::LintFault;
use crate::lint_tasks::{Catalog, Defect};
use crate::lint_tools::{Lookup, lookup};

fn unread(catalog: &Catalog, task: &str) -> Result<(), LintFault> {
    if task.starts_with("./") {
        return Ok(());
    }
    if let Some(path) = catalog.toml_files.first() {
        return Err(LintFault::TaskFolderToml {
            task: task.to_owned(),
            path: path.clone(),
        });
    }
    Ok(())
}

fn linked(catalog: &Catalog, task: &str) -> Result<(), LintFault> {
    match catalog.links.first() {
        Some(link) if !task.starts_with("./") => Err(LintFault::TaskFolderLink {
            task: task.to_owned(),
            path: link.path.clone(),
            kind: link.kind,
        }),
        _ => Ok(()),
    }
}

fn guard(catalog: &Catalog, name: &str) -> Result<(), LintFault> {
    let task = name.to_owned();
    let providers = catalog.files.get(name);
    let used = || providers.into_iter().flatten().filter(|p| !p.skipped);
    if let Some(provider) = used().find(|p| p.defect.is_some()) {
        let path = provider.path.as_str().to_owned();
        return Err(match provider.defect {
            Some(Defect::Symlink) => LintFault::TaskFileSymlink { task, path },
            Some(Defect::Submodule) => LintFault::TaskFileSubmodule { task, path },
            Some(Defect::Filtered) => LintFault::TaskFileFiltered { task, path },
            _ => LintFault::TaskFileNotExecutable { task, path },
        });
    }
    if let Some((provider, key)) = used().find_map(|p| p.header.map(|key| (p, key))) {
        return Err(LintFault::TaskFileHeader {
            task,
            path: provider.path.as_str().to_owned(),
            key,
        });
    }
    match (catalog.declared.contains_key(name), used().next()) {
        (true, Some(provider)) => Err(LintFault::TaskDefinedTwice {
            task,
            path: provider.path.as_str().to_owned(),
        }),
        _ => Ok(()),
    }
}

fn exists(catalog: &Catalog, task: &str) -> Result<(), LintFault> {
    let providers = catalog.files.get(task);
    if providers.is_none()
        && catalog
            .gitlinks
            .iter()
            .any(|link| task.starts_with(link.as_str()))
    {
        return Err(LintFault::TaskFileSubmodule {
            task: task.to_owned(),
            path: task.to_owned(),
        });
    }
    let provided = providers.is_some_and(|all| all.iter().any(|p| !p.skipped));
    if catalog.declared.contains_key(task) || provided {
        Ok(())
    } else {
        Err(LintFault::TaskMissing(task.to_owned()))
    }
}

fn used_tools(
    definition: &Declared,
    tools: &ToolPins,
    allowed: &BTreeSet<&str>,
    task: &str,
) -> Result<(), LintFault> {
    for used in &definition.tools {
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
    Ok(())
}

fn follow<'a>(
    catalog: &'a Catalog,
    task: &str,
    key: &'static str,
    call: &'a Call,
    queue: &mut Vec<&'a str>,
) -> Result<(), LintFault> {
    let edge = |target: &str| LintFault::TaskEdge {
        task: task.to_owned(),
        key,
        target: Some(target.to_owned()),
    };
    match call {
        Call::Pattern(target) => Err(LintFault::TaskPattern {
            task: task.to_owned(),
            key,
            target: target.clone(),
        }),
        Call::Task(target) => match catalog.declared.get_key_value(target) {
            Some((name, _)) => {
                queue.push(name);
                Ok(())
            }
            None => Err(edge(target)),
        },
    }
}

pub(crate) fn check(
    catalog: &Catalog,
    tools: &ToolPins,
    task: &str,
    named: &[String],
) -> Result<(), LintFault> {
    unread(catalog, task)?;
    linked(catalog, task)?;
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
        guard(catalog, name)?;
        if name == task {
            exists(catalog, task)?;
        }
        for definition in catalog.declared.get(name).into_iter().flatten() {
            if definition.extends {
                return Err(LintFault::TaskExtends(task.to_owned()));
            }
            if definition.file {
                return Err(LintFault::TaskEdge {
                    task: task.to_owned(),
                    key: "file",
                    target: None,
                });
            }
            used_tools(definition, tools, &allowed, task)?;
            for (key, call) in &definition.calls {
                follow(catalog, task, key, call, &mut queue)?;
            }
        }
    }
    Ok(())
}
