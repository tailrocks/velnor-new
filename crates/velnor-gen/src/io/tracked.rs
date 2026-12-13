// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::Stdio;

use velnor_model::{
    HOMEBREW_CONFIG_PATH, JOB_AUTHORITY_CONFIG_PATH, MISE_VERSION_PATH, RELEASE_CONFIG_PATH,
    RepoPath, RepoView, WORKFLOWS_CONFIG_PATH,
};
use velnor_release::{ReleaseFiles, build_setup_paths};
use velnor_rust::CONFIG_PATH;

use super::{Error, Process, program};

const SYMLINK_MODE: &[u8] = b"120000";
const GITLINK_MODE: &[u8] = b"160000";
const REGULAR_MODE: &[u8] = b"100644";
const EXECUTABLE_MODE: &[u8] = b"100755";

/// Configuration that is read only through the tracked view. Git hides an
/// untracked or ignored file from that view, so a file on disk is refused
/// instead of being silently replaced by defaults.
const CONFIG_FILES: [RepoPath; 6] = [
    CONFIG_PATH,
    RELEASE_CONFIG_PATH,
    HOMEBREW_CONFIG_PATH,
    WORKFLOWS_CONFIG_PATH,
    JOB_AUTHORITY_CONFIG_PATH,
    MISE_VERSION_PATH,
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub paths: BTreeSet<RepoPath>,
    pub symlinks: BTreeSet<RepoPath>,
    pub gitlinks: BTreeSet<RepoPath>,
    pub executables: BTreeSet<RepoPath>,
    pub filtered: BTreeSet<RepoPath>,
}

pub(super) fn index_blob(root: &Path, path: &RepoPath) -> Option<Vec<u8>> {
    let object = format!(":0:{path}");
    let output = Process::new("git")
        .args(["cat-file", "blob", object.as_str()])
        .current_dir(root)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub(super) fn tracked(root: &Path) -> Result<Listing, Error> {
    let listing = index_listing(root)?;
    refuse_untracked_config(root, &listing.paths)?;
    Ok(listing)
}

fn refuse_untracked_config(root: &Path, tracked: &BTreeSet<RepoPath>) -> Result<(), Error> {
    for path in CONFIG_FILES {
        if tracked.contains(&path) {
            continue;
        }
        let file = root.join(path.as_str());
        match fs::symlink_metadata(&file) {
            Ok(_) => return Err(Error::UntrackedConfig(path)),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(Error::File(file, error)),
        }
    }
    Ok(())
}

pub fn index_listing(root: &Path) -> Result<Listing, Error> {
    let listing = program(
        root,
        "git",
        &[OsStr::new("ls-files"), OsStr::new("-s"), OsStr::new("-z")],
    )?;
    let mut paths = BTreeSet::new();
    let mut symlinks = BTreeSet::new();
    let mut gitlinks = BTreeSet::new();
    let mut executables = BTreeSet::new();
    for entry in listing
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let (meta, name) = entry
            .split_at_checked(entry.iter().position(|byte| *byte == b'\t').unwrap_or(0))
            .ok_or_else(|| Error::Repository("unreadable git index entry".to_owned()))?;
        let text = std::str::from_utf8(name.get(1..).unwrap_or_default()).map_err(|_| {
            Error::Repository(format!(
                "tracked path {:?} is not UTF-8",
                String::from_utf8_lossy(name)
            ))
        })?;
        let path = RepoPath::new(text).map_err(|e| Error::Repository(e.to_string()))?;
        if meta.starts_with(SYMLINK_MODE) {
            symlinks.insert(path.clone());
        }
        if meta.starts_with(GITLINK_MODE) {
            gitlinks.insert(path.clone());
        }
        if meta.starts_with(EXECUTABLE_MODE) {
            executables.insert(path.clone());
        }
        paths.insert(path);
    }
    let filtered = filtered(root, &paths)?;
    Ok(Listing {
        paths,
        symlinks,
        gitlinks,
        executables,
        filtered,
    })
}

fn filtered(root: &Path, paths: &BTreeSet<RepoPath>) -> Result<BTreeSet<RepoPath>, Error> {
    let label = "git check-attr (needs Git 2.40 or later)".to_owned();
    let failed = |error: std::io::Error| Error::Program(label.clone(), error.to_string());
    let mut child = Process::new("git")
        .args(["check-attr", "--cached", "-z", "--stdin", "filter"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Error::Program(label.clone(), "no standard input".to_owned()))?;
    let output = std::thread::scope(|scope| {
        let writer = scope.spawn(move || {
            paths.iter().try_for_each(|path| {
                stdin
                    .write_all(path.as_str().as_bytes())
                    .and_then(|()| stdin.write_all(&[0]))
            })
        });
        let output = child.wait_with_output();
        writer.join().ok();
        output
    })
    .map_err(failed)?;
    if !output.status.success() {
        return Err(Error::Program(
            label,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    let fields: Vec<&[u8]> = output.stdout.split(|byte| *byte == 0).collect();
    Ok(fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|[_, _, value]| !matches!(*value, b"unspecified" | b"unset"))
        .filter_map(|[path, _, _]| std::str::from_utf8(path).ok())
        .filter_map(|path| RepoPath::new(path).ok())
        .collect())
}

pub(super) fn build_setup_of(files: &BTreeMap<RepoPath, Vec<u8>>) -> Vec<String> {
    build_setup_paths(&ReleaseFiles {
        release_toml: files
            .get(&RELEASE_CONFIG_PATH)
            .and_then(|bytes| String::from_utf8(bytes.clone()).ok()),
        ..ReleaseFiles::default()
    })
}

fn has_commit(root: &Path) -> Result<bool, Error> {
    let label = "git rev-parse".to_owned();
    let output = Process::new("git")
        .args(["rev-parse", "--verify", "--quiet", "HEAD"])
        .current_dir(root)
        .output()
        .map_err(|error| Error::Program(label.clone(), error.to_string()))?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(Error::Program(
            label,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )),
    }
}

pub(super) fn uncommitted(root: &Path, paths: &[String]) -> Result<BTreeSet<RepoPath>, Error> {
    if paths.is_empty() {
        return Ok(BTreeSet::new());
    }
    let listing = if has_commit(root)? {
        let mut args: Vec<&OsStr> = ["ls-tree", "-z", "HEAD", "--"]
            .into_iter()
            .map(OsStr::new)
            .collect();
        args.extend(paths.iter().map(OsStr::new));
        program(root, "git", &args)?
    } else {
        Vec::new()
    };
    let committed: BTreeSet<&[u8]> = listing
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            let (meta, name) = entry.split_at(tab);
            (meta.starts_with(REGULAR_MODE) || meta.starts_with(EXECUTABLE_MODE))
                .then(|| name.get(1..))
                .flatten()
        })
        .collect();
    Ok(paths
        .iter()
        .filter(|path| !committed.contains(path.as_bytes()))
        .filter_map(|path| RepoPath::new(path).ok())
        .collect())
}

pub(super) fn tracked_sizes(root: &Path, view: &RepoView) -> BTreeMap<RepoPath, u64> {
    view.tracked_paths
        .iter()
        .filter_map(|path| {
            let metadata = std::fs::symlink_metadata(root.join(path.as_str())).ok()?;
            metadata.is_file().then(|| (path.clone(), metadata.len()))
        })
        .collect()
}
