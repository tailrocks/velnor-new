// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

pub(crate) fn census(text: &str) -> Result<Vec<String>, String> {
    let stream: TokenStream = text.parse().map_err(|error| format!("{error}"))?;
    let mut hits = Vec::new();
    walk(stream, &mut hits);
    Ok(hits)
}

fn walk(stream: TokenStream, hits: &mut Vec<String>) {
    for tree in stream {
        if let TokenTree::Group(group) = tree {
            if is_version_tuple(&group) {
                hits.push(group.to_string());
            }
            walk(group.stream(), hits);
        }
    }
}

fn is_version_tuple(group: &Group) -> bool {
    if group.delimiter() != Delimiter::Parenthesis {
        return false;
    }
    let mut parts: Vec<Vec<TokenTree>> = vec![Vec::new()];
    for tree in group.stream() {
        match &tree {
            TokenTree::Punct(punct) if punct.as_char() == ',' => parts.push(Vec::new()),
            _ => parts.last_mut().map_or((), |part| part.push(tree)),
        }
    }
    if parts.last().is_some_and(Vec::is_empty) {
        parts.pop();
    }
    match parts.as_slice() {
        [major, minor, patch] => {
            integer(major) == Some(0) && integer(minor) == Some(1) && integer(patch).is_some()
        }
        _ => false,
    }
}

fn integer(part: &[TokenTree]) -> Option<u64> {
    let [TokenTree::Literal(literal)] = part else {
        return None;
    };
    let text = literal.to_string().replace('_', "");
    let (digits, radix) = match text.strip_prefix("0x") {
        Some(rest) => (rest, 16),
        None => (text.as_str(), 10),
    };
    let end = digits.find(|c: char| !c.is_digit(radix)).unwrap_or(digits.len());
    u64::from_str_radix(&digits[..end], radix).ok()
}

pub(crate) fn rust_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| format!("{}: {error}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|error| error.to_string())?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub(crate) fn tree_census(root: &Path) -> Result<Vec<String>, String> {
    let mut hits = Vec::new();
    for file in rust_files(root)? {
        let text = fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
        for hit in census(&text).map_err(|error| format!("{}: {error}", file.display()))? {
            hits.push(format!("{}: {hit}", file.display()));
        }
    }
    Ok(hits)
}

pub(crate) fn construction_census(path: &str, text: &str) -> Result<Vec<String>, String> {
    let _ = (path, text);
    Ok(Vec::new())
}

pub(crate) fn workspace_census(root: &Path) -> Result<Vec<String>, String> {
    let _ = root;
    Ok(Vec::new())
}
