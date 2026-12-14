// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_release::FormulaName;

use super::error::{HomebrewVerifyError, ItemKind};
use super::tree::{EntryKind, Tree};

const RENAME_FILES: [&str; 3] = [
    "formula_renames.json",
    "cask_renames.json",
    "tap_migrations.json",
];
const FORMULA_RENAME_FILES: [&str; 2] = ["formula_renames.json", "tap_migrations.json"];
const CASK_RENAME_FILES: [&str; 2] = ["cask_renames.json", "tap_migrations.json"];
const ALIAS_ROOT: &str = "aliases";
const LEGACY_ROOT: &str = "homebrewformula";
pub(super) const FORMULA_ROOT: &str = "formula";
pub(super) const CASK_ROOT: &str = "casks";

pub(super) fn under(path: &str, root: &str) -> bool {
    path.to_ascii_lowercase()
        .strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[must_use]
pub fn is_resolver_path(path: &str) -> bool {
    let folded = path.to_ascii_lowercase();
    RENAME_FILES.contains(&folded.as_str())
        || under(path, ALIAS_ROOT)
        || under(path, LEGACY_ROOT)
        || (!folded.contains('/') && folded.strip_suffix(".rb").is_some())
}

#[must_use]
pub fn rename_file_paths(tree: &Tree) -> Vec<&str> {
    tree.entries()
        .map(|(path, _)| path)
        .filter(|path| RENAME_FILES.contains(&path.to_ascii_lowercase().as_str()))
        .collect()
}

fn shadow(kind: ItemKind, path: &str, name: &FormulaName) -> HomebrewVerifyError {
    HomebrewVerifyError::ResolverShadow {
        kind,
        path: path.to_owned(),
        name: name.to_string(),
    }
}

fn shadows(path: &str, name: &FormulaName) -> bool {
    let folded = path.to_ascii_lowercase();
    if folded == format!("{ALIAS_ROOT}/{name}") {
        return true;
    }
    let file = format!("{name}.rb");
    let searched = !folded.contains('/') || under(path, FORMULA_ROOT) || under(path, LEGACY_ROOT);
    searched
        && folded.rsplit('/').next() == Some(file.as_str())
        && path != format!("Formula/{file}")
}

fn cask_shadows(path: &str, name: &FormulaName) -> bool {
    let folded = path.to_ascii_lowercase();
    let file = format!("{name}.rb");
    under(path, CASK_ROOT)
        && folded.rsplit('/').next() == Some(file.as_str())
        && path != format!("Casks/{file}")
}

pub fn rename_keys(path: &str, bytes: &[u8]) -> Result<BTreeSet<String>, HomebrewVerifyError> {
    serde_json::from_slice::<BTreeMap<String, serde_json::Value>>(bytes)
        .map(|object| object.into_keys().collect())
        .map_err(|_| HomebrewVerifyError::Malformed(format!("{path} is not a JSON object")))
}

pub fn check_layout(
    tree: &Tree,
    names: &[&FormulaName],
    keys: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), HomebrewVerifyError> {
    let Some(first) = names.first() else {
        return Ok(());
    };
    for (path, kind) in tree.entries() {
        let linked = matches!(kind, EntryKind::Symlink | EntryKind::Gitlink);
        if linked && (is_resolver_path(path) || under(path, FORMULA_ROOT)) {
            return Err(shadow(ItemKind::Formula, path, first));
        }
    }
    for name in names {
        if let Some((path, _)) = tree.entries().find(|(path, _)| shadows(path, name)) {
            return Err(shadow(ItemKind::Formula, path, name));
        }
        if let Some((path, _)) = keys.iter().find(|(path, set)| {
            FORMULA_RENAME_FILES.contains(&path.to_ascii_lowercase().as_str())
                && set.contains(name.as_str())
        }) {
            return Err(shadow(ItemKind::Formula, path, name));
        }
    }
    Ok(())
}

pub fn check_cask_layout(
    tree: &Tree,
    names: &[&FormulaName],
    keys: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), HomebrewVerifyError> {
    let Some(first) = names.first() else {
        return Ok(());
    };
    for (path, kind) in tree.entries() {
        let linked = matches!(kind, EntryKind::Symlink | EntryKind::Gitlink);
        if linked && (is_resolver_path(path) || under(path, CASK_ROOT)) {
            return Err(shadow(ItemKind::Cask, path, first));
        }
    }
    for name in names {
        if let Some((path, _)) = tree.entries().find(|(path, _)| cask_shadows(path, name)) {
            return Err(shadow(ItemKind::Cask, path, name));
        }
        if let Some((path, _)) = keys.iter().find(|(path, set)| {
            CASK_RENAME_FILES.contains(&path.to_ascii_lowercase().as_str())
                && set.contains(name.as_str())
        }) {
            return Err(shadow(ItemKind::Cask, path, name));
        }
    }
    Ok(())
}

pub fn check_case_collisions<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<(), HomebrewVerifyError> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    for path in paths {
        let prefixes = path
            .match_indices('/')
            .map(|(index, _)| &path[..index])
            .chain(std::iter::once(path));
        for original in prefixes {
            let known = *seen
                .entry(original.to_ascii_lowercase())
                .or_insert(original);
            if known != original {
                return Err(HomebrewVerifyError::CaseCollision {
                    first: known.to_owned(),
                    second: original.to_owned(),
                });
            }
        }
    }
    Ok(())
}
