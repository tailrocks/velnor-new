// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::Read as _;
use std::path::Path;

use flate2::read::ZlibDecoder;
use sha1_smol::Sha1;

mod checkout;
mod pack;
mod refs;

pub(crate) use checkout::{CheckoutSpec, verify_checkout};
pub(crate) use refs::{resolve_ref, verify_tag_ref};

const MAX_OBJECT: u64 = 64 * 1024 * 1024;
const OBJECT_BUDGET: usize = 500_000;
const TREE_MODE: u32 = 0o040_000;
const REGULAR_FILE: u32 = 0o100_644;
const EXECUTABLE_FILE: u32 = 0o100_755;
const SYMLINK: u32 = 0o120_000;
const MAX_TREE_ENTRIES: usize = 100_000;
const MAX_TREE_NAME: usize = 1024;
const MAX_PATH_BYTES: usize = 4096;
const PATH_BUDGET: usize = 8 * 1024 * 1024;
const MAX_TREE_DEPTH: usize = 64;

fn present(mirror: &Path, oid: &[u8; 20]) -> bool {
    let hex = hex_of(oid);
    let loose = mirror.join("objects").join(&hex[..2]).join(&hex[2..]);
    std::fs::symlink_metadata(loose).is_ok_and(|meta| meta.is_file())
        || pack::pack_location(mirror, oid).is_some()
}

pub(crate) fn contains(mirror: &Path, id: &str) -> bool {
    oid_bytes(id).is_some_and(|oid| present(mirror, &oid))
}

pub(crate) fn mirror_usable(mirror: &Path) -> bool {
    let real_file = |path: &Path| {
        std::fs::symlink_metadata(path)
            .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
    };
    let real_dir = |path: &Path| {
        std::fs::symlink_metadata(path)
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
    };
    real_file(&mirror.join("HEAD"))
        && real_file(&mirror.join("config"))
        && real_dir(&mirror.join("refs"))
        && real_dir(&mirror.join("objects"))
}

fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn oid_bytes(hex: &str) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut out = [0_u8; 20];
    for (index, byte) in out.iter_mut().enumerate() {
        let high = digit(*hex.as_bytes().get(index * 2)?)?;
        let low = digit(*hex.as_bytes().get(index * 2 + 1)?)?;
        *byte = (high << 4) | low;
    }
    Some(out)
}

fn hex_of(oid: &[u8; 20]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for byte in oid {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn is_oid(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn lowercase(text: &str) -> String {
    text.to_ascii_lowercase()
}

fn split_header(bytes: &[u8]) -> Option<(&'static str, &[u8])> {
    let end = bytes.iter().position(|byte| *byte == 0)?;
    let header = std::str::from_utf8(&bytes[..end]).ok()?;
    let (kind, size) = header.split_once(' ')?;
    let kind = match kind {
        "commit" => "commit",
        "tree" => "tree",
        "blob" => "blob",
        "tag" => "tag",
        _ => return None,
    };
    let size: u64 = size.parse().ok()?;
    let body = &bytes[end + 1..];
    if u64::try_from(body.len()).ok()? != size {
        return None;
    }
    Some((kind, body))
}

fn inflate(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let file = File::open(path).ok()?;
    let mut decoder = ZlibDecoder::new(file).take(limit);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).ok()?;
    Some(out)
}

struct Object {
    kind: &'static str,
    body: Vec<u8>,
}

fn read_loose(path: &Path) -> Option<Object> {
    let bytes = inflate(path, MAX_OBJECT)?;
    let (kind, body) = split_header(&bytes)?;
    Some(Object {
        kind,
        body: body.to_vec(),
    })
}

fn oid_matches(object: &Object, oid: &[u8; 20]) -> bool {
    let mut hasher = Sha1::new();
    hasher.update(format!("{} {}\0", object.kind, object.body.len()).as_bytes());
    hasher.update(&object.body);
    hasher.digest().bytes() == *oid
}

fn read_oid_in(mirror: &Path, oid: &[u8; 20], packs: Option<&pack::Packs>) -> Option<Object> {
    let hex = hex_of(oid);
    let loose = mirror.join("objects").join(&hex[..2]).join(&hex[2..]);
    let object = match std::fs::symlink_metadata(&loose) {
        Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => read_loose(&loose)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let (pack, at) = match packs {
                Some(packs) => packs.location(oid)?,
                None => pack::pack_location(mirror, oid)?,
            };
            pack::read_pack_at(&pack, at, mirror, packs, 0)?
        }
        _ => return None,
    };
    oid_matches(&object, oid).then_some(object)
}

fn read_oid(mirror: &Path, oid: &[u8; 20]) -> Option<Object> {
    read_oid_in(mirror, oid, None)
}

fn read_object_in(mirror: &Path, hex: &str, packs: &pack::Packs) -> Option<Object> {
    let oid = oid_bytes(hex)?;
    read_oid_in(mirror, &oid, Some(packs))
}

fn read_object(mirror: &Path, hex: &str) -> Option<Object> {
    let oid = oid_bytes(hex)?;
    read_oid(mirror, &oid)
}

struct TreeEntry {
    mode: u32,
    name: Vec<u8>,
    oid: [u8; 20],
}

fn parse_tree(bytes: &[u8]) -> Option<Vec<TreeEntry>> {
    let mut out = Vec::new();
    let mut at = 0_usize;
    while at < bytes.len() {
        if out.len() >= MAX_TREE_ENTRIES {
            return None;
        }
        let space = bytes[at..].iter().position(|byte| *byte == b' ')? + at;
        let mode_text = std::str::from_utf8(&bytes[at..space]).ok()?;
        let mode = u32::from_str_radix(mode_text, 8).ok()?;
        let nul = bytes[space + 1..].iter().position(|byte| *byte == 0)? + space + 1;
        let name = &bytes[space + 1..nul];
        if name.is_empty() || name.len() > MAX_TREE_NAME || name.contains(&b'/') {
            return None;
        }
        let start = nul + 1;
        let oid: [u8; 20] = bytes.get(start..start + 20)?.try_into().ok()?;
        out.push(TreeEntry {
            mode,
            name: name.to_vec(),
            oid,
        });
        at = start + 20;
    }
    Some(out)
}

fn commit_tree(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let line = text.lines().next()?;
    let tree = line.strip_prefix("tree ")?;
    is_oid(tree).then(|| lowercase(tree))
}

pub(crate) enum TreeFile {
    Missing,
    NotRegular,
    Blob(Vec<u8>),
    Unreadable,
}

enum Lookup {
    Entry(TreeEntry),
    Missing,
    Unreadable,
}

fn commit_root(mirror: &Path, sha: &str) -> Option<String> {
    let commit = read_object(mirror, &lowercase(sha))?;
    if commit.kind != "commit" {
        return None;
    }
    commit_tree(&commit.body)
}

fn lookup_entry(mirror: &Path, tree_hex: &str, name: &[u8]) -> Lookup {
    let Some(object) = read_object(mirror, tree_hex) else {
        return Lookup::Unreadable;
    };
    if object.kind != "tree" {
        return Lookup::Unreadable;
    }
    let Some(entries) = parse_tree(&object.body) else {
        return Lookup::Unreadable;
    };
    entries
        .into_iter()
        .find(|entry| entry.name == name)
        .map_or(Lookup::Missing, Lookup::Entry)
}

pub(crate) fn read_root_file(mirror: &Path, sha: &str, name: &str) -> TreeFile {
    let packs = pack::Packs::load(mirror);
    let Some(tree) = commit_root(mirror, sha) else {
        return TreeFile::Unreadable;
    };
    match lookup_entry(mirror, &tree, name.as_bytes()) {
        Lookup::Missing => TreeFile::Missing,
        Lookup::Unreadable => TreeFile::Unreadable,
        Lookup::Entry(entry) => {
            if !matches!(entry.mode, REGULAR_FILE | EXECUTABLE_FILE) {
                return TreeFile::NotRegular;
            }
            match read_oid_in(mirror, &entry.oid, Some(&packs)) {
                Some(object) if object.kind == "blob" => TreeFile::Blob(object.body),
                _ => TreeFile::Unreadable,
            }
        }
    }
}

pub(crate) fn tree_entries(mirror: &Path, sha: &str) -> Option<Vec<(String, u32)>> {
    let packs = pack::Packs::load(mirror);
    let root = commit_root(mirror, sha)?;
    let mut out = Vec::new();
    let mut stack = vec![(String::new(), root, 0_usize)];
    let mut budget = OBJECT_BUDGET;
    let mut path_budget = PATH_BUDGET;
    while let Some((prefix, tree_hex, depth)) = stack.pop() {
        if depth > MAX_TREE_DEPTH || budget == 0 {
            return None;
        }
        budget -= 1;
        let object = read_object_in(mirror, &tree_hex, &packs)?;
        if object.kind != "tree" {
            return None;
        }
        let entries = parse_tree(&object.body)?;
        for entry in entries {
            if budget == 0 {
                return None;
            }
            budget -= 1;
            let name = String::from_utf8_lossy(&entry.name);
            let path = if prefix.is_empty() {
                name.into_owned()
            } else {
                format!("{prefix}/{name}")
            };
            if path.len() > MAX_PATH_BYTES {
                return None;
            }
            path_budget = path_budget.checked_sub(path.len())?;
            out.push((path.clone(), entry.mode));
            if entry.mode == TREE_MODE {
                stack.push((path, hex_of(&entry.oid), depth + 1));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oid_parsing_accepts_only_forty_hex_digits() {
        assert!(oid_bytes(&"a".repeat(40)).is_some());
        assert!(oid_bytes(&"A".repeat(40)).is_some());
        assert!(oid_bytes(&"g".repeat(40)).is_none());
        assert!(oid_bytes(&"a".repeat(39)).is_none());
    }
}
