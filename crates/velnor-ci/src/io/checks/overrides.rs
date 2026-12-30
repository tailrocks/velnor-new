// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use crate::error::CiError;
use crate::escape::inert;

use super::super::fetch_credentials::aliases;
use super::super::fetch_toolchain::chosen;

const BUILT_IN: &[&str] = &[
    "add",
    "bench",
    "build",
    "check",
    "clean",
    "doc",
    "fetch",
    "fix",
    "generate-lockfile",
    "install",
    "metadata",
    "package",
    "publish",
    "remove",
    "run",
    "rustc",
    "rustdoc",
    "test",
    "tree",
    "update",
    "vendor",
];

pub(super) fn refuse(root: &Path, directory: &Path, run: &[String]) -> Result<(), CiError> {
    let directories: Vec<&Path> = directory
        .ancestors()
        .take_while(|ancestor| ancestor.starts_with(root))
        .collect();
    if run.first().is_some_and(|program| program == "cargo") {
        if changes_directory(run) {
            return Err(CiError::new(
                "a cargo command changes directory with -C, past the aliases the guard reads; name the directory in the dir of the check",
            ));
        }
        let declared = aliases(&directories)?;
        if let Some(name) = resolvable(run).find(|word| declared.contains(*word)) {
            return Err(CiError::new(format!(
                "the checkout declares a Cargo alias {:?}, which would replace the declared command",
                inert(name)
            )));
        }
    }
    if chosen().is_none() && directories.iter().any(|d| names_a_path(d)) {
        return Err(CiError::new(
            "a rust-toolchain file of the checkout names a toolchain path, so the change would supply its own cargo",
        ));
    }
    Ok(())
}

fn resolvable(run: &[String]) -> impl Iterator<Item = &String> {
    let mut words = run.iter().skip(1);
    let mut subcommand = None;
    let mut unreadable = false;
    while let Some(word) = words.next() {
        if matches!(word.as_str(), "--color" | "--config" | "--explain" | "-Z") {
            words.next();
        } else if value_follows_cluster(word) {
            unreadable = true;
            break;
        } else if !word.starts_with(['-', '+']) {
            subcommand = Some(word);
            break;
        }
    }
    let every = unreadable || subcommand.is_some_and(|word| !BUILT_IN.contains(&word.as_str()));
    subcommand
        .into_iter()
        .chain(words.take_while(move |word| every && *word != "--"))
}

fn value_follows_cluster(word: &str) -> bool {
    short_flags(word) && word.ends_with('Z')
}

fn changes_directory(run: &[String]) -> bool {
    run.iter()
        .skip(1)
        .take_while(|word| *word != "--")
        .any(|word| short_flags(word) && word.contains('C'))
}

fn short_flags(word: &str) -> bool {
    word.starts_with('-') && !word.starts_with("--")
}

fn names_a_path(directory: &Path) -> bool {
    ["rust-toolchain", "rust-toolchain.toml"]
        .iter()
        .any(|name| {
            std::fs::read_to_string(directory.join(name))
                .ok()
                .and_then(|text| text.parse::<toml::Table>().ok())
                .and_then(|table| table.get("toolchain")?.as_table().cloned())
                .is_some_and(|toolchain| toolchain.contains_key("path"))
        })
}
