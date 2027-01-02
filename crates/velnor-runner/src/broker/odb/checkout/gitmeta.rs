// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

pub(super) fn hooks_clean(git: &Path) -> bool {
    let hooks = git.join("hooks");
    match std::fs::symlink_metadata(&hooks) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
            let Ok(entries) = std::fs::read_dir(&hooks) else {
                return false;
            };
            entries.flatten().all(|entry| {
                let name = entry.file_name();
                let bytes = name.as_bytes();
                bytes.ends_with(b".sample")
                    && std::fs::symlink_metadata(entry.path())
                        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
            })
        }
        _ => false,
    }
}

fn regular_git_file(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
    {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

fn sparse_bool(value: &str) -> bool {
    value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false")
}

fn worktree_config_safe(git: &Path) -> bool {
    let path = git.join("config.worktree");
    let Some(text) = regular_git_file(&path) else {
        return std::fs::symlink_metadata(&path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
    };
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let inner = rest.split(']').next().unwrap_or_default().trim();
            let lower = inner.to_ascii_lowercase();
            if lower != "core" {
                return false;
            }
            section = lower;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match (section.as_str(), key.as_str()) {
            ("core", "sparsecheckout" | "sparsecheckoutcone") if sparse_bool(value) => {}
            _ => return false,
        }
    }
    true
}

pub(super) fn config_safe(git: &Path, remote: &str) -> bool {
    let path = git.join("config");
    let Some(text) = regular_git_file(&path) else {
        return false;
    };
    let mut section = String::new();
    let mut core = [false; 5];
    let mut fetch_graph = false;
    let mut worktree_config = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            let inner = rest.split(']').next().unwrap_or_default().trim();
            let lower = inner.to_ascii_lowercase();
            let name = lower.split_whitespace().next().unwrap_or_default();
            if !matches!(
                name,
                "core" | "gc" | "maintenance" | "fetch" | "remote" | "branch" | "extensions"
            ) {
                return false;
            }
            if name == "remote" && !lower.starts_with("remote \"origin\"") {
                return false;
            }
            name.clone_into(&mut section);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return false;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let flag = |slot: &mut bool| {
            *slot = true;
        };
        match (section.as_str(), key.as_str()) {
            ("core", "repositoryformatversion") if value == "0" => {}
            (
                "core",
                "filemode" | "bare" | "logallrefupdates" | "ignorecase" | "precomposeunicode",
            )
            | ("remote", "fetch" | "tagopt")
            | ("branch", "remote" | "merge") => {}
            ("remote", "url") if value == remote => {}
            ("core", "sparsecheckout" | "sparsecheckoutcone") if sparse_bool(value) => {}
            ("extensions", "worktreeconfig") if sparse_bool(value) => {
                worktree_config = value.eq_ignore_ascii_case("true");
            }
            ("core", "ignorestat") if value.eq_ignore_ascii_case("false") => flag(&mut core[0]),
            ("core", "trustctime") if value.eq_ignore_ascii_case("true") => flag(&mut core[1]),
            ("core", "fsmonitor") if value.eq_ignore_ascii_case("false") => flag(&mut core[2]),
            ("gc", "auto") if value == "0" => flag(&mut core[3]),
            ("maintenance", "auto") if value.eq_ignore_ascii_case("false") => flag(&mut core[4]),
            ("fetch", "writecommitgraph") if value.eq_ignore_ascii_case("false") => {
                fetch_graph = true;
            }
            _ => return false,
        }
    }
    if worktree_config {
        if !worktree_config_safe(git) {
            return false;
        }
    } else if std::fs::symlink_metadata(git.join("config.worktree")).is_ok() {
        return false;
    }
    core.iter().all(|seen| *seen) && fetch_graph
}

fn regular_entries(directory: &Path, allowed: &[&str]) -> bool {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return false;
        };
        if !allowed.contains(&name) {
            return false;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        if meta.is_dir()
            && !matches!(
                name,
                "objects" | "refs" | "logs" | "hooks" | "info" | "branches"
            )
        {
            return false;
        }
    }
    true
}

pub(super) fn contents_clean(git: &Path, mirror: &Path) -> bool {
    const ALLOWED: &[&str] = &[
        "HEAD",
        "config",
        "config.worktree",
        "index",
        "objects",
        "refs",
        "logs",
        "hooks",
        "info",
        "description",
        "branches",
        "shallow",
        "ORIG_HEAD",
        "FETCH_HEAD",
        "packed-refs",
        "sparse-checkout",
        "commondir",
        "worktrees",
    ];
    if !regular_entries(git, ALLOWED) {
        return false;
    }
    match std::fs::symlink_metadata(git.join("info")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
            if !regular_entries(
                &git.join("info"),
                &["exclude", "attributes", "sparse-checkout"],
            ) {
                return false;
            }
        }
        _ => return false,
    }
    let alternates = git.join("objects/info/alternates");
    match std::fs::symlink_metadata(&alternates) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
            let Ok(expected) = std::path::absolute(mirror.join("objects")) else {
                return false;
            };
            std::fs::read_to_string(&alternates)
                .is_ok_and(|text| text.lines().eq([expected.to_string_lossy().as_ref()]))
        }
        _ => false,
    }
}
