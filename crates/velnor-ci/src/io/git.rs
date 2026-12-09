// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdout, Command, Stdio};

use velnor_model::RepoPath;
use velnor_rust::{is_plain_source, is_rust_source};

use crate::error::CiError;

const BASE: &str = "HEAD^1";
const BASE_BYTES_CAP: usize = 4 << 20;
const HEAD: &str = "HEAD";
const PLAIN_CHECK_CAP: usize = 256;
const MERGED: &str = "HEAD^2";
const SHA_VARIABLE: &str = "GITHUB_SHA";

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(args);
    command
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, CiError> {
    let output = git_command(root, args)
        .output()
        .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(CiError::new(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

fn git_with_input<T>(
    root: &Path,
    args: &[&str],
    input: &[u8],
    read: impl FnOnce(BufReader<ChildStdout>) -> Option<T>,
) -> Option<T> {
    let mut child = git_command(root, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let output = std::thread::scope(|scope| {
        let writer = std::thread::Builder::new()
            .spawn_scoped(scope, move || stdin.write_all(input))
            .ok()?;
        let output = read(BufReader::new(stdout));
        writer.join().ok()?.ok()?;
        output
    });
    if child.wait().ok()?.success() {
        output
    } else {
        None
    }
}

fn checked_out(root: &Path, expected: Option<&str>) -> Result<(), CiError> {
    let head = String::from_utf8_lossy(&git(root, &["rev-parse", "--verify", HEAD])?)
        .trim()
        .to_owned();
    let named = std::env::var(SHA_VARIABLE).ok();
    if named.as_deref() != Some(head.as_str()) || expected.is_some_and(|sha| sha != head) {
        return Err(CiError::new(format!(
            "HEAD is not the commit of the event named by {SHA_VARIABLE}, so git cannot tell which files the event changes"
        )));
    }
    let dirty = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=no",
            "--ignore-submodules=none",
        ],
    )?;
    if !dirty.is_empty() {
        return Err(CiError::new(
            "tracked files differ from HEAD in the index or the worktree, so the commit diff does not describe the files being analysed",
        ));
    }
    Ok(())
}

pub(super) fn pull_request_base(root: &Path) -> Result<String, CiError> {
    git(root, &["rev-parse", "--verify", "--quiet", MERGED]).map_err(|_| {
        CiError::new("HEAD is not a merge commit, so git cannot tell which files the pull request changes; check out with fetch-depth: 2")
    })?;
    checked_out(root, None)?;
    Ok(BASE.to_owned())
}

pub(super) fn range_base(root: &Path, base: &str, head: &str) -> Result<String, CiError> {
    if !object_name(base) || !object_name(head) {
        return Err(CiError::new(format!(
            "the event names {base:?} and {head:?}, which are not both commit ids"
        )));
    }
    checked_out(root, Some(head))?;
    git(root, &["merge-base", "--is-ancestor", base, HEAD]).map_err(|_| {
        CiError::new(format!(
            "{base} is not an ancestor of {head} in this checkout, so git cannot tell which files the event changes"
        ))
    })?;
    Ok(base.to_owned())
}

fn object_name(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text.bytes().all(|b| b.is_ascii_hexdigit())
        && text.bytes().any(|b| b != b'0')
}

pub(super) fn changed_files(root: &Path, base: &str) -> Result<BTreeSet<RepoPath>, CiError> {
    let listing = git(
        root,
        &["diff", "--no-renames", "--name-only", "-z", base, HEAD],
    )?;
    String::from_utf8(listing)
        .map_err(|_| CiError::new("git listed a path that is not UTF-8"))?
        .split_terminator('\0')
        .map(|name| RepoPath::new(name).map_err(|error| CiError::new(format!("{name}: {error}"))))
        .collect()
}

pub(super) fn base_files(
    root: &Path,
    base: &str,
    wanted: &[RepoPath],
) -> BTreeMap<RepoPath, String> {
    if wanted.is_empty() {
        return BTreeMap::new();
    }
    let mut input = String::new();
    for path in wanted {
        input.push_str(base);
        input.push(':');
        input.push_str(path.as_str());
        input.push('\0');
    }
    git_with_input(
        root,
        &["cat-file", "-Z", "--batch"],
        input.as_bytes(),
        |stdout| read_base_blobs(stdout, wanted),
    )
    .unwrap_or_default()
}

fn read_base_blobs(
    mut stdout: impl BufRead,
    paths: &[RepoPath],
) -> Option<BTreeMap<RepoPath, String>> {
    let mut kept = BTreeMap::new();
    let mut total = 0;
    let mut capped = false;
    let mut header = Vec::new();
    let mut bytes = Vec::new();
    for path in paths {
        header.clear();
        stdout.read_until(0, &mut header).ok()?;
        let header = std::str::from_utf8(header.strip_suffix(&[0])?).ok()?;
        if header.ends_with(" missing") {
            continue;
        }
        let (oid, object) = header.split_once(' ')?;
        let (kind, size) = object.split_once(' ')?;
        if !object_name(oid) || kind != "blob" {
            return None;
        }
        let size = size.parse::<u64>().ok()?;
        bytes.clear();
        stdout.by_ref().take(size).read_to_end(&mut bytes).ok()?;
        if u64::try_from(bytes.len()).ok()? != size {
            return None;
        }
        let mut delimiter = [0];
        stdout.read_exact(&mut delimiter).ok()?;
        if delimiter != [0] {
            return None;
        }
        let Ok(text) = String::from_utf8(std::mem::take(&mut bytes)) else {
            continue;
        };
        if capped {
            continue;
        }
        total += text.len();
        if total > BASE_BYTES_CAP {
            capped = true;
            continue;
        }
        kept.insert(path.clone(), text);
    }
    stdout.fill_buf().ok()?.is_empty().then_some(kept)
}

pub(super) fn unplain_paths(root: &Path, base: &str) -> Result<BTreeSet<RepoPath>, CiError> {
    let listing = git(
        root,
        &[
            "diff",
            "--no-renames",
            "--raw",
            "-z",
            "--no-abbrev",
            base,
            HEAD,
        ],
    )?;
    let text = String::from_utf8(listing)
        .map_err(|_| CiError::new("git listed a path that is not UTF-8"))?;
    let fields: Vec<&str> = text.split_terminator('\0').collect();
    let mut unplain = BTreeSet::new();
    let mut edited = Vec::new();
    for entry in fields.chunks(2) {
        let [meta, name] = entry else {
            return Err(CiError::new("git listed a change without a path"));
        };
        let path =
            RepoPath::new(*name).map_err(|error| CiError::new(format!("{name}: {error}")))?;
        if in_place(meta) {
            edited.push(path);
        } else {
            unplain.insert(path);
        }
    }
    let sources: Vec<RepoPath> = edited
        .iter()
        .filter(|path| is_rust_source(path))
        .cloned()
        .collect();
    if sources.len() > PLAIN_CHECK_CAP {
        unplain.extend(sources);
    } else {
        let before = plain_blobs(root, base, &sources);
        let after = plain_blobs(root, HEAD, &sources);
        unplain.extend(
            sources
                .into_iter()
                .filter(|path| !before.contains(path) || !after.contains(path)),
        );
    }
    Ok(unplain)
}

fn in_place(meta: &str) -> bool {
    let fields: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
    matches!(
        fields.as_slice(),
        [before, after, _, _, "M"] if before == after && matches!(*before, "100644" | "100755")
    )
}

fn plain_blobs(root: &Path, revision: &str, paths: &[RepoPath]) -> BTreeSet<RepoPath> {
    if paths.is_empty() {
        return BTreeSet::new();
    }
    let mut input = String::new();
    for path in paths {
        input.push_str(revision);
        input.push(':');
        input.push_str(path.as_str());
        input.push('\0');
    }
    git_with_input(
        root,
        &["cat-file", "-Z", "--batch"],
        input.as_bytes(),
        |stdout| read_plain_blobs(stdout, paths),
    )
    .unwrap_or_default()
}

fn read_plain_blobs(mut stdout: impl BufRead, paths: &[RepoPath]) -> Option<BTreeSet<RepoPath>> {
    let mut plain = BTreeSet::new();
    let mut header = Vec::new();
    let mut bytes = Vec::new();
    for path in paths {
        header.clear();
        stdout.read_until(0, &mut header).ok()?;
        let header = std::str::from_utf8(header.strip_suffix(&[0])?).ok()?;
        if header.ends_with(" missing") {
            continue;
        }
        let (oid, object) = header.split_once(' ')?;
        let (kind, size) = object.split_once(' ')?;
        if !object_name(oid) {
            return None;
        }
        let size = size.parse::<u64>().ok()?;
        bytes.clear();
        stdout.by_ref().take(size).read_to_end(&mut bytes).ok()?;
        let mut delimiter = [0];
        stdout.read_exact(&mut delimiter).ok()?;
        if delimiter != [0] {
            return None;
        }
        if kind == "blob" && is_plain_source(path, &bytes) {
            plain.insert(path.clone());
        }
    }
    stdout.fill_buf().ok()?.is_empty().then_some(plain)
}
