// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_release::FormulaName;

use super::error::HomebrewVerifyError;
use super::tree::{EntryKind, Tree};

pub const RENAME_FILES: [&str; 2] = ["formula_renames.json", "tap_migrations.json"];
const FORMULA_ROOT: &str = "Formula";
const ALIAS_ROOT: &str = "Aliases";
const LEGACY_ROOT: &str = "HomebrewFormula";

fn under(path: &str, root: &str) -> bool {
    path.strip_prefix(root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[must_use]
pub fn is_resolver_path(path: &str) -> bool {
    RENAME_FILES.contains(&path)
        || under(path, ALIAS_ROOT)
        || under(path, LEGACY_ROOT)
        || (!path.contains('/') && path.strip_suffix(".rb").is_some())
}

fn shadow(path: &str, name: &FormulaName) -> HomebrewVerifyError {
    HomebrewVerifyError::ResolverShadow {
        path: path.to_owned(),
        name: name.to_string(),
    }
}

fn shadows(path: &str, name: &FormulaName) -> bool {
    if path == format!("{ALIAS_ROOT}/{name}") {
        return true;
    }
    let file = format!("{name}.rb");
    let searched = !path.contains('/') || under(path, FORMULA_ROOT) || under(path, LEGACY_ROOT);
    searched && path.rsplit('/').next() == Some(file.as_str()) && path != format!("Formula/{file}")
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
            return Err(shadow(path, first));
        }
    }
    for name in names {
        if let Some((path, _)) = tree.entries().find(|(path, _)| shadows(path, name)) {
            return Err(shadow(path, name));
        }
        if let Some((path, _)) = keys.iter().find(|(_, set)| set.contains(name.as_str())) {
            return Err(shadow(path, name));
        }
    }
    Ok(())
}
