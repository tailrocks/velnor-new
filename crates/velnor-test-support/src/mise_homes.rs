// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const MISE_ACTIVATION_NAMES: [&str; 2] = ["MISE_SHELL", "MISE_DIFF"];

fn is_mise_activation(name: &OsStr) -> bool {
    let text = name.to_string_lossy();
    text.starts_with("__MISE_") || MISE_ACTIVATION_NAMES.contains(&text.as_ref())
}

pub fn clear_mise_activation(command: &mut Command) {
    let mut names: Vec<OsString> = std::env::vars_os()
        .map(|(name, _)| name)
        .chain(
            command
                .get_envs()
                .filter_map(|(name, value)| value.map(|_| name.to_os_string())),
        )
        .filter(|name| is_mise_activation(name))
        .collect();
    names.sort();
    names.dedup();
    for name in names {
        command.env_remove(name);
    }
}

pub fn isolate_mise<'a>(command: &'a mut Command, scratch: &Path) -> &'a mut Command {
    clear_mise_activation(command);
    let mise = scratch.join("mise");
    for (name, file) in [
        ("MISE_DATA_DIR", "data"),
        ("MISE_CACHE_DIR", "cache"),
        ("MISE_STATE_DIR", "state"),
        ("MISE_GLOBAL_CONFIG_FILE", "global.toml"),
    ] {
        command.env(name, mise.join(file));
    }
    command
        .env("MISE_TRUSTED_CONFIG_PATHS", scratch)
        .env("MISE_DISABLE_TOOLS", "rust")
        .env("MISE_OFFLINE", "1")
}

#[must_use]
pub fn temporary_mise_links(data: &Path) -> Vec<(PathBuf, PathBuf)> {
    links_into_temporary(data, &std::env::temp_dir())
}

const MAX_SYMLINK_DEPTH: usize = 40;

fn links_into_temporary(data: &Path, run: &Path) -> Vec<(PathBuf, PathBuf)> {
    let resolved = resolve_path(run);
    let roots: Vec<PathBuf> = ["/tmp", "/var/folders"]
        .into_iter()
        .map(PathBuf::from)
        .chain([resolved, run.to_path_buf()])
        .map(|root| one_spelling(&root))
        .collect();
    let inside = one_spelling(&resolve_path(data));
    let tools = entries(&data.join("installs"));
    let versions: Vec<PathBuf> = tools.iter().flat_map(|tool| entries(tool)).collect();
    tools
        .into_iter()
        .chain(versions)
        .filter_map(|link| {
            let target = symlink_target(&link)?;
            let plain = one_spelling(&resolve_path(&link_target(&link, &target)));
            (!plain.starts_with(&inside) && roots.iter().any(|root| plain.starts_with(root)))
                .then_some((link, target))
        })
        .collect()
}

fn symlink_target(path: &Path) -> Option<PathBuf> {
    let metadata = std::fs::symlink_metadata(path)
        .unwrap_or_else(|error| unreachable!("cannot inspect {}: {error}", path.display()));
    if !metadata.file_type().is_symlink() {
        return None;
    }
    Some(
        std::fs::read_link(path)
            .unwrap_or_else(|error| unreachable!("cannot read link {}: {error}", path.display())),
    )
}

fn link_target(link: &Path, target: &Path) -> PathBuf {
    if target.is_absolute() {
        target.to_path_buf()
    } else {
        link.parent()
            .map_or_else(|| target.to_path_buf(), |parent| parent.join(target))
    }
}

enum Step {
    Root,
    CurDir,
    Parent,
    Normal(std::ffi::OsString),
}

fn push_components_front(queue: &mut VecDeque<Step>, path: &Path) {
    for component in path.components().rev() {
        queue.push_front(match component {
            Component::RootDir | Component::Prefix(_) => Step::Root,
            Component::CurDir => Step::CurDir,
            Component::ParentDir => Step::Parent,
            Component::Normal(name) => Step::Normal(name.to_os_string()),
        });
    }
}

fn resolve_path(path: &Path) -> PathBuf {
    let mut pending = VecDeque::new();
    if path.is_absolute() {
        push_components_front(&mut pending, path);
    } else {
        let absolute = std::path::absolute(path).unwrap_or_else(|error| {
            unreachable!("cannot make {} absolute: {error}", path.display())
        });
        push_components_front(&mut pending, &absolute);
    }
    let mut resolved = PathBuf::new();
    let mut missing_depth = 0usize;
    let mut hops = 0usize;
    while let Some(step) = pending.pop_front() {
        match step {
            Step::Root => {
                resolved = PathBuf::from("/");
                missing_depth = 0;
            }
            Step::CurDir => {}
            Step::Parent => {
                if missing_depth > 0 {
                    resolved.pop();
                    missing_depth -= 1;
                } else if resolved != Path::new("/") {
                    resolved.pop();
                }
            }
            Step::Normal(name) => {
                resolved.push(&name);
                if missing_depth > 0 {
                    missing_depth += 1;
                } else {
                    match std::fs::symlink_metadata(&resolved) {
                        Ok(metadata) if metadata.file_type().is_symlink() => {
                            hops += 1;
                            if hops > MAX_SYMLINK_DEPTH {
                                unreachable!("too many symlinks resolving {}", path.display());
                            }
                            let target = std::fs::read_link(&resolved).unwrap_or_else(|error| {
                                unreachable!("cannot read link {}: {error}", resolved.display())
                            });
                            resolved.pop();
                            push_components_front(&mut pending, &target);
                        }
                        Ok(_) => {}
                        Err(error) if is_absent(&error) => {
                            missing_depth = 1;
                        }
                        Err(error) => {
                            unreachable!("cannot inspect {}: {error}", resolved.display());
                        }
                    }
                }
            }
        }
    }
    resolved
}

fn is_absent(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

fn one_spelling(path: &Path) -> PathBuf {
    match path.strip_prefix("/private") {
        Ok(rest) if rest.starts_with("tmp") || rest.starts_with("var") => Path::new("/").join(rest),
        _ => path.to_path_buf(),
    }
}

fn entries(directory: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(directory) {
        Ok(found) => found
            .map(|entry| {
                entry
                    .unwrap_or_else(|error| {
                        unreachable!("cannot read {}: {error}", directory.display())
                    })
                    .path()
            })
            .collect(),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Vec::new()
        }
        Err(error) => unreachable!("cannot read {}: {error}", directory.display()),
    }
}

#[must_use]
pub fn machine_temporary_mise_links() -> Vec<(PathBuf, PathBuf)> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = set("HOME").map(|home| PathBuf::from(home).join(".local/share/mise"));
    let configured = set("MISE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| set("XDG_DATA_HOME").map(|root| PathBuf::from(root).join("mise")))
        .or_else(|| home.clone());
    let mut directories: Vec<PathBuf> = configured.into_iter().chain(home).collect();
    directories.sort();
    directories.dedup();
    directories
        .into_iter()
        .flat_map(|data| temporary_mise_links(&data))
        .collect()
}

#[expect(
    clippy::missing_panics_doc,
    reason = "assertion helper: callers rely on the panic"
)]
pub fn assert_no_temporary_mise_links() {
    assert_eq!(
        machine_temporary_mise_links(),
        Vec::new(),
        "mise installs point into a temporary directory"
    );
}

#[cfg(test)]
#[path = "mise_homes_tests.rs"]
mod tests;
