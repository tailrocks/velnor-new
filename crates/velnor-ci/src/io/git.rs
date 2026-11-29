// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use velnor_model::RepoPath;
use velnor_rust::{is_plain_source, is_rust_source};

use crate::error::CiError;

const BASE: &str = "HEAD^1";
const BASE_BYTES_CAP: usize = 4 << 20;
const HEAD: &str = "HEAD";
const PLAIN_CHECK_CAP: usize = 256;
const MERGED: &str = "HEAD^2";
const SHA_VARIABLE: &str = "GITHUB_SHA";

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, CiError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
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
    let mut kept = BTreeMap::new();
    let mut bytes = 0;
    for path in wanted {
        let object = format!("{base}:{}", path.as_str());
        let Some(text) = git(root, &["show", &object])
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            continue;
        };
        bytes += text.len();
        if bytes > BASE_BYTES_CAP {
            break;
        }
        kept.insert(path.clone(), text);
    }
    kept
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
        let base_plain = plain_blobs(root, base, &sources);
        let head_plain = plain_blobs(root, HEAD, &sources);
        unplain.extend(
            sources
                .into_iter()
                .filter(|path| !base_plain.contains(path) || !head_plain.contains(path)),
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
    batched_plain_blobs(root, revision, paths).unwrap_or_default()
}

fn batched_plain_blobs(
    root: &Path,
    revision: &str,
    paths: &[RepoPath],
) -> std::io::Result<BTreeSet<RepoPath>> {
    let requests: Vec<&RepoPath> = paths
        .iter()
        .filter(|path| !path.as_str().contains('\n'))
        .collect();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other("git cat-file has no pipes"));
    };
    let found = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut writer = BufWriter::new(stdin);
            let _ = requests
                .iter()
                .try_for_each(|path| writeln!(writer, "{revision}:{}", path.as_str()))
                .and_then(|()| writer.flush());
        });
        let found = read_plain(BufReader::new(stdout), &requests);
        let _ = child.kill();
        found
    });
    let _ = child.wait();
    found
}

fn read_plain(
    mut reader: impl BufRead,
    requests: &[&RepoPath],
) -> std::io::Result<BTreeSet<RepoPath>> {
    let mut plain = BTreeSet::new();
    for path in requests {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let fields: Vec<&str> = header.trim_end_matches('\n').split(' ').collect();
        let [_, kind, size] = fields.as_slice() else {
            continue;
        };
        let size: u64 = size.parse().map_err(|_| {
            std::io::Error::other("git cat-file printed a size that is not a number")
        })?;
        let mut bytes = Vec::new();
        reader.by_ref().take(size).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        reader.read_exact(&mut [0; 1])?;
        if *kind == "blob" && is_plain_source(path, &bytes) {
            plain.insert((*path).clone());
        }
    }
    Ok(plain)
}
