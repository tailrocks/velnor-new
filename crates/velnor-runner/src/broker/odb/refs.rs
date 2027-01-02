// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::{Object, is_oid, lowercase, read_object};

const MAX_SYMREF_HOPS: usize = 5;
const MAX_TAG_HOPS: usize = 5;

fn read_trimmed(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned())
}

fn loose_tag_target(mirror: &Path, hex: &str) -> Option<String> {
    let object = read_object(mirror, hex)?;
    if object.kind != "tag" {
        return None;
    }
    let text = std::str::from_utf8(&object.body).ok()?;
    let target = text.lines().next()?.strip_prefix("object ")?;
    is_oid(target).then(|| lowercase(target))
}

fn resolve_direct(mirror: &Path, name: &str, hops: usize) -> Option<String> {
    if hops > MAX_SYMREF_HOPS {
        return None;
    }
    let candidate = mirror.join(name);
    if let Some(text) = read_trimmed(&candidate) {
        if let Some(target) = text.strip_prefix("ref: ") {
            return resolve_direct(mirror, target.trim(), hops + 1);
        }
        return is_oid(&text).then(|| lowercase(&text));
    }
    packed_lookup(mirror, name)
}

fn packed_lookup(mirror: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(mirror.join("packed-refs")).ok()?;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let Some((sha, reference)) = line.split_once(' ') else {
            continue;
        };
        if reference != name || !is_oid(sha) {
            continue;
        }
        if let Some(peeled) = lines.clone().next().and_then(|next| next.strip_prefix('^'))
            && is_oid(peeled)
        {
            return Some(lowercase(peeled));
        }
        return Some(lowercase(sha));
    }
    None
}

fn peel_tag(mirror: &Path, mut sha: String) -> String {
    for _ in 0..MAX_TAG_HOPS {
        let Some(target) = loose_tag_target(mirror, &sha) else {
            return sha;
        };
        sha = target;
    }
    sha
}

pub(crate) fn resolve_ref(mirror: &Path, name: &str) -> Option<(String, String)> {
    if is_oid(name) {
        let sha = lowercase(name);
        return Some((sha.clone(), sha));
    }
    let mut candidates = Vec::new();
    if name.starts_with("refs/") || name == "HEAD" {
        candidates.push(name.to_owned());
    } else {
        candidates.push(format!("refs/heads/{name}"));
        candidates.push(format!("refs/tags/{name}"));
    }
    for candidate in candidates {
        if let Some(sha) = resolve_direct(mirror, &candidate, 0) {
            let peeled = if candidate.starts_with("refs/tags/") {
                peel_tag(mirror, sha)
            } else {
                sha
            };
            if is_oid(&peeled) {
                return Some((lowercase(&peeled), candidate));
            }
        }
    }
    None
}

fn tag_target(object: &Object) -> Option<String> {
    if object.kind != "tag" {
        return None;
    }
    let text = std::str::from_utf8(&object.body).ok()?;
    let target = text.lines().next()?.strip_prefix("object ")?;
    is_oid(target).then(|| lowercase(target))
}

pub(crate) fn verify_tag_ref(mirror: &Path, reference: &str, sha: &str) -> bool {
    let Some(mut current) = resolve_direct(mirror, reference, 0) else {
        return false;
    };
    for _ in 0..MAX_TAG_HOPS {
        let Some(object) = read_object(mirror, &current) else {
            return false;
        };
        if object.kind == "commit" {
            return current == lowercase(sha);
        }
        let Some(next) = tag_target(&object) else {
            return false;
        };
        current = next;
    }
    false
}
