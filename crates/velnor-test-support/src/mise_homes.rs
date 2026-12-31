// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub fn isolate_mise<'a>(command: &'a mut Command, scratch: &Path) -> &'a mut Command {
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("__MISE_") || text == "MISE_SHELL" {
            command.env_remove(&name);
        }
    }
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

fn resolve_path(path: &Path) -> PathBuf {
    let mut current = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut hops = 0usize;
    loop {
        match std::fs::canonicalize(&current) {
            Ok(base) => return rebuild(base, tail),
            Err(error) if is_absent(&error) => match std::fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    hops += 1;
                    if hops > MAX_SYMLINK_DEPTH {
                        unreachable!("too many symlinks resolving {}", path.display());
                    }
                    let target = std::fs::read_link(&current).unwrap_or_else(|error| {
                        unreachable!("cannot read link {}: {error}", current.display())
                    });
                    current = link_target(&current, &target);
                }
                Ok(_) => {
                    if !peel_into(&mut current, &mut tail) {
                        return rebuild(current, tail);
                    }
                }
                Err(meta_error) if is_absent(&meta_error) => {
                    if !peel_into(&mut current, &mut tail) {
                        return rebuild(current, tail);
                    }
                }
                Err(meta_error) => {
                    unreachable!("cannot inspect {}: {meta_error}", current.display());
                }
            },
            Err(error) => unreachable!("cannot resolve {}: {error}", path.display()),
        }
    }
}

fn is_absent(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

fn peel_into(current: &mut PathBuf, tail: &mut Vec<std::ffi::OsString>) -> bool {
    let Some((parent, name)) = peel(current) else {
        return false;
    };
    tail.push(name);
    *current = parent;
    true
}

fn peel(path: &Path) -> Option<(PathBuf, std::ffi::OsString)> {
    let parent = path.parent()?.to_path_buf();
    match path.components().next_back()? {
        Component::Normal(name) => Some((parent, name.to_os_string())),
        Component::ParentDir => Some((parent, "..".into())),
        Component::CurDir => Some((parent, ".".into())),
        Component::RootDir | Component::Prefix(_) => None,
    }
}

fn rebuild(base: PathBuf, tail: Vec<std::ffi::OsString>) -> PathBuf {
    let mut resolved = base;
    for name in tail.into_iter().rev() {
        resolved.push(name);
    }
    normalize(&resolved)
}

fn normalize(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match normalized.components().next_back() {
                Some(Component::RootDir) => {}
                None => normalized.push(".."),
                _ => {
                    normalized.pop();
                }
            },
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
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
