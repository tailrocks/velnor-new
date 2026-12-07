// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::error::CiError;
use crate::tools_home::{CARGO_BIN, locate_stage, roots};
use crate::tools_local::HOME_PATHS;
use crate::tree_removal::remove_tree;

mod stage;
use stage::{discard, promote_stage, refresh_stage, refuse_unsupported};

const FORMAT: &str = "velnor-tools-anchor-v2";
pub const MALFORMED_ANCHOR: &str = "malformed";
const SET_MAX_BYTES: u64 = 1 << 20;
const ANCHOR_MAX_BYTES: u64 = 1024;
const FILE_MAX_BYTES: u64 = 2 << 30;
const TREE_MAX_BYTES: u64 = 16 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub file_bytes: u64,
    pub tree_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file_bytes: FILE_MAX_BYTES,
            tree_bytes: TREE_MAX_BYTES,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Verb {
    Read,
    Check,
    Record,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discard {
    NoAnchor,
    BadAnchor,
    Mismatch,
    Unreadable(String),
    Untrusted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Anchored(String),
    Unanchored(Discard),
    NothingRestored,
    Verified,
    Discarded(Discard),
    Recorded(String),
    Matches(String),
    Differs(Discard),
}

fn field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn is_component_list(relative: &Path) -> bool {
    let parts: Vec<_> = relative
        .components()
        .map(|part| part.as_os_str().as_bytes())
        .collect();
    matches!(
        parts.as_slice(),
        [
            b".rustup",
            b"toolchains",
            _,
            b"lib",
            b"rustlib",
            b"components"
        ]
    )
}

fn sorted_lines(file: fs::File, content: &mut blake3::Hasher) -> std::io::Result<u64> {
    let mut bytes = Vec::new();
    let read = file.take(SET_MAX_BYTES + 1).read_to_end(&mut bytes)? as u64;
    let mut lines: Vec<&[u8]> = bytes.split_inclusive(|byte| *byte == b'\n').collect();
    lines.sort_unstable();
    for line in lines {
        field(content, line);
    }
    Ok(read)
}

struct Walk<'a> {
    base: &'a Path,
    logical: &'a Path,
}

fn entry(
    hasher: &mut blake3::Hasher,
    walk: &Walk<'_>,
    path: &Path,
    limits: &Limits,
    spent: &mut u64,
) -> Result<(), String> {
    let tail = path.strip_prefix(walk.base).unwrap_or(path);
    let relative_path = if tail.as_os_str().is_empty() {
        walk.logical.to_path_buf()
    } else {
        walk.logical.join(tail)
    };
    let relative = relative_path.as_path();
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot stat {}: {error}", relative.display()))?;
    let kind = metadata.file_type();
    let mode = (metadata.mode() & 0o7777).to_le_bytes();
    if kind.is_symlink() {
        let target = fs::read_link(path)
            .map_err(|error| format!("cannot read link {}: {error}", relative.display()))?;
        field(hasher, b"l");
        field(hasher, relative.as_os_str().as_bytes());
        field(hasher, target.as_os_str().as_bytes());
    } else if kind.is_file() {
        let length = metadata.len();
        if length > limits.file_bytes {
            return Err(format!(
                "{} is larger than the file limit",
                relative.display()
            ));
        }
        if metadata.blocks().saturating_mul(512) < length {
            return Err(format!("{} is a sparse file", relative.display()));
        }
        *spent = spent.saturating_add(length);
        if *spent > limits.tree_bytes {
            return Err(format!(
                "the tree is larger than the limit at {}",
                relative.display()
            ));
        }
        let file = fs::File::open(path)
            .map_err(|error| format!("cannot open {}: {error}", relative.display()))?;
        let mut content = blake3::Hasher::new();
        let read = if is_component_list(relative) && length <= SET_MAX_BYTES {
            sorted_lines(file, &mut content)
        } else {
            std::io::copy(&mut file.take(length.saturating_add(1)), &mut content)
        }
        .map_err(|error| format!("cannot read {}: {error}", relative.display()))?;
        if read != length {
            return Err(format!("{} changed while it was read", relative.display()));
        }
        field(hasher, b"f");
        field(hasher, relative.as_os_str().as_bytes());
        field(hasher, &mode);
        field(hasher, content.finalize().as_bytes());
    } else if kind.is_dir() {
        field(hasher, b"d");
        field(hasher, relative.as_os_str().as_bytes());
        field(hasher, &mode);
        let mut children: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|error| format!("cannot list {}: {error}", relative.display()))?
            .map(|child| child.map(|child| child.path()))
            .collect::<Result<_, _>>()
            .map_err(|error| format!("cannot list {}: {error}", relative.display()))?;
        children.sort_by(|a, b| a.as_os_str().as_bytes().cmp(b.as_os_str().as_bytes()));
        for child in children {
            entry(hasher, walk, &child, limits, spent)?;
        }
    } else {
        return Err(format!(
            "{} is not a file, a directory or a link",
            relative.display()
        ));
    }
    Ok(())
}

pub fn digest(home: &Path) -> Result<String, String> {
    digest_within(home, &Limits::default())
}

pub fn digest_within(home: &Path, limits: &Limits) -> Result<String, String> {
    digest_with(home, None, limits)
}

pub fn digest_staged(home: &Path, runner_temp: &Path) -> Result<String, String> {
    digest_with(home, Some(runner_temp), &Limits::default())
}

fn digest_with(home: &Path, staged: Option<&Path>, limits: &Limits) -> Result<String, String> {
    let mut spent = 0;
    let mut hasher = blake3::Hasher::new();
    let found = roots(home).map_err(|refusal| refusal.to_string())?;
    for (path, located) in &found.found {
        field(&mut hasher, path.as_bytes());
        let staged_here = staged.filter(|_| *path == CARGO_BIN);
        let (base, logical, root) = if let Some(temp) = staged_here {
            let stage = locate_stage(temp).map_err(|refusal| refusal.to_string())?;
            (
                stage.clone().unwrap_or_default(),
                Path::new(CARGO_BIN),
                stage,
            )
        } else {
            let root = located.clone().map_err(|refusal| refusal.to_string())?;
            (found.home.clone(), Path::new(""), root)
        };
        match root {
            None => field(&mut hasher, b"absent"),
            Some(root) => entry(
                &mut hasher,
                &Walk {
                    base: &base,
                    logical,
                },
                &root,
                limits,
                &mut spent,
            )?,
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

#[derive(Debug, Clone, Copy)]
pub struct Anchor<'a>(pub &'a str);

#[derive(Debug, Clone, Copy)]
pub struct Recording<'a> {
    pub anchor: Anchor<'a>,
    pub file: &'a Path,
    pub runner_temp: Option<&'a Path>,
    pub trusted: bool,
    pub verified: bool,
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn expected(anchor: &Anchor<'_>) -> Result<String, Discard> {
    match anchor.0 {
        "" => Err(Discard::NoAnchor),
        digest if is_digest(digest) => Ok(digest.to_owned()),
        _ => Err(Discard::BadAnchor),
    }
}

pub fn read(file: &Path, matched: bool) -> Verdict {
    if !matched {
        return Verdict::Unanchored(Discard::NoAnchor);
    }
    let Ok(metadata) = fs::symlink_metadata(file) else {
        return Verdict::Unanchored(Discard::NoAnchor);
    };
    if !metadata.is_file() || metadata.len() > ANCHOR_MAX_BYTES {
        return Verdict::Unanchored(Discard::BadAnchor);
    }
    fs::read_to_string(file)
        .ok()
        .and_then(|text| {
            text.strip_suffix('\n')
                .and_then(|line| line.strip_prefix(FORMAT))
                .and_then(|rest| rest.strip_prefix(' '))
                .filter(|hex| is_digest(hex))
                .map(str::to_owned)
        })
        .map_or(Verdict::Unanchored(Discard::BadAnchor), Verdict::Anchored)
}

fn malformed_anchor(file: &Path) -> bool {
    matches!(read(file, true), Verdict::Unanchored(Discard::BadAnchor))
}

fn compare(home: &Path, temp: &Path, anchor: &Anchor<'_>) -> Result<(), Discard> {
    let expected = expected(anchor)?;
    let actual = digest_staged(home, temp).map_err(Discard::Unreadable)?;
    if actual == expected {
        Ok(())
    } else {
        Err(Discard::Mismatch)
    }
}

fn anchor_unusable(anchor: &Anchor<'_>, file: &Path) -> bool {
    match expected(anchor) {
        Err(Discard::NoAnchor) => malformed_anchor(file),
        Err(_) => true,
        Ok(_) => false,
    }
}

pub fn check(
    home: &Path,
    runner_temp: &Path,
    anchor: &Anchor<'_>,
    file: &Path,
) -> Result<Verdict, CiError> {
    refuse_unsupported(home, runner_temp)?;
    let unusable = anchor_unusable(anchor, file);
    let present = HOME_PATHS
        .iter()
        .filter(|path| **path != CARGO_BIN)
        .any(|path| fs::symlink_metadata(home.join(path)).is_ok())
        || !matches!(locate_stage(runner_temp), Ok(None));
    if !present {
        return Ok(if unusable {
            Verdict::Discarded(Discard::BadAnchor)
        } else {
            Verdict::NothingRestored
        });
    }
    let outcome = if unusable {
        Err(Discard::BadAnchor)
    } else {
        compare(home, runner_temp, anchor)
    };
    match outcome {
        Ok(()) => {
            promote_stage(home, runner_temp)?;
            Ok(Verdict::Verified)
        }
        Err(reason) => {
            discard(home, runner_temp)?;
            Ok(Verdict::Discarded(reason))
        }
    }
}

pub fn record(home: &Path, recording: &Recording<'_>) -> Result<Verdict, CiError> {
    if !recording.trusted {
        return Ok(Verdict::Differs(Discard::Untrusted));
    }
    let actual = match digest(home) {
        Ok(actual) => actual,
        Err(reason) => return Ok(Verdict::Differs(Discard::Unreadable(reason))),
    };
    let matches = expected(&recording.anchor).is_ok_and(|anchor| anchor == actual);
    if !matches && recording.verified {
        return Ok(Verdict::Differs(Discard::Mismatch));
    }
    if let Some(temp) = recording.runner_temp
        && let Err(reason) = refresh_stage(home, temp)
    {
        return Ok(Verdict::Differs(Discard::Unreadable(reason)));
    }
    if matches {
        return Ok(Verdict::Matches(actual));
    }
    write_anchor(recording.file, &actual)?;
    Ok(Verdict::Recorded(actual))
}

fn write_anchor(anchor: &Path, digest: &str) -> Result<(), CiError> {
    let fail = |error: std::io::Error| {
        CiError::new(format!(
            "cannot write the anchor {}: {error}",
            anchor.display()
        ))
    };
    let parent = anchor.parent().unwrap_or(Path::new("."));
    remove_tree(parent).map_err(fail)?;
    fs::create_dir_all(parent).map_err(fail)?;
    let staged = parent.join(format!(".anchor-{}", std::process::id()));
    fs::write(&staged, format!("{FORMAT} {digest}\n")).map_err(fail)?;
    fs::rename(&staged, anchor).map_err(fail)
}
