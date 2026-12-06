// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod change;
mod error;
mod proposal;
mod record;
mod resolver;
mod tree;

use std::collections::{BTreeMap, BTreeSet};

use velnor_release::homebrew::{Existing, Version, parse_release_urls};
use velnor_release::{FormulaConfig, FormulaName, HomebrewConfig, TapRepo};

pub use self::change::{Change, ChangeKind, parse_changes};
pub use self::error::HomebrewVerifyError;
pub use self::proposal::{check_proposal, same_repository_head};
pub use self::record::{DetectRow, detect_rows};
pub use self::resolver::{RENAME_FILES, check_layout, is_resolver_path, rename_keys};
pub use self::tree::{EntryKind, Tree};
use crate::homebrew::{
    AttestationVerifier, Limits, Outcome, TapSource, UpdateError, UpdateMode, update_formula,
};

const FORMULA_ROOT: &str = "Formula";
const GUARDED_ROOTS: [&str; 2] = [".velnor/", ".github/"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub formulas: BTreeMap<FormulaName, ChangeKind>,
    pub guarded: BTreeSet<String>,
}

fn formula_name(path: &str) -> Result<Option<FormulaName>, HomebrewVerifyError> {
    if path == FORMULA_ROOT {
        return Err(HomebrewVerifyError::NotRegularFile {
            path: path.to_owned(),
        });
    }
    let Some(rest) = path
        .strip_prefix(FORMULA_ROOT)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return Ok(None);
    };
    rest.strip_suffix(".rb")
        .and_then(|name| FormulaName::parse(name).ok())
        .map(Some)
        .ok_or_else(|| HomebrewVerifyError::UnexpectedChange {
            path: path.to_owned(),
        })
}

pub fn classify(changes: &[Change]) -> Result<Classification, HomebrewVerifyError> {
    let mut formulas = BTreeMap::new();
    for change in changes {
        if let Some(name) = formula_name(&change.path)? {
            formulas.insert(name, change.kind);
        }
    }
    if let Some(change) = changes.iter().find(|change| is_resolver_path(&change.path)) {
        return Err(HomebrewVerifyError::ResolverChange {
            path: change.path.clone(),
        });
    }
    let guarded = changes
        .iter()
        .filter(|change| {
            GUARDED_ROOTS
                .iter()
                .any(|root| change.path.starts_with(root))
        })
        .map(|change| change.path.clone())
        .collect();
    Ok(Classification { formulas, guarded })
}

impl Classification {
    pub fn check_regular(&self, tree: &Tree) -> Result<(), HomebrewVerifyError> {
        for (name, kind) in &self.formulas {
            let path = format!("{FORMULA_ROOT}/{name}.rb");
            if *kind != ChangeKind::Deleted && tree.get(&path) != Some(EntryKind::File) {
                return Err(HomebrewVerifyError::NotRegularFile { path });
            }
        }
        Ok(())
    }
}

pub fn admit<'a>(
    classification: &Classification,
    config: &'a HomebrewConfig,
    gated: &BTreeSet<FormulaName>,
) -> Result<Vec<&'a FormulaConfig>, HomebrewVerifyError> {
    if let (Some(path), Some(name)) = (
        classification.guarded.iter().next(),
        classification.formulas.keys().next(),
    ) {
        return Err(HomebrewVerifyError::CoChange {
            path: path.clone(),
            name: name.to_string(),
        });
    }
    let mut changed = Vec::new();
    for (name, kind) in &classification.formulas {
        let listed = config.formulas.iter().find(|formula| formula.name == *name);
        let label = name.to_string();
        match (kind, listed) {
            (ChangeKind::Deleted, Some(_)) => {
                return Err(HomebrewVerifyError::ListedFormulaDeleted { name: label });
            }
            (ChangeKind::Deleted, None) => {}
            (_, None) => return Err(HomebrewVerifyError::NotListed { name: label }),
            (_, Some(_)) if !gated.contains(name) => {
                return Err(HomebrewVerifyError::NotGated { name: label });
            }
            (_, Some(formula)) => changed.push(formula),
        }
    }
    Ok(changed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified<'a> {
    pub formula: &'a FormulaConfig,
    pub text: String,
    pub version: Version,
}

pub fn verify_formula<'a>(
    formula: &'a FormulaConfig,
    tap: &TapRepo,
    base: Option<&str>,
    head: &str,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
) -> Result<Verified<'a>, HomebrewVerifyError> {
    let name = formula.name.to_string();
    let wrap = |error: UpdateError| HomebrewVerifyError::Update {
        name: name.clone(),
        error,
    };
    let identity = parse_release_urls(head, formula).map_err(|error| wrap(error.into()))?;
    let existing = match base {
        None => Existing::Absent,
        Some(text) => Existing::classify(text, formula).map_err(|error| wrap(error.into()))?,
    };
    let report = update_formula(
        formula,
        tap,
        UpdateMode::Dispatch(&identity.tag),
        &existing,
        source,
        verifier,
        &Limits::RELEASE,
    )
    .map_err(wrap)?;
    match report.outcome {
        Outcome::Updated(updated) if updated.text == head => Ok(Verified {
            formula,
            text: updated.text,
            version: updated.version,
        }),
        Outcome::Updated(_) => Err(HomebrewVerifyError::Differs {
            name,
            tag: identity.tag,
        }),
        _ => Err(HomebrewVerifyError::NothingNew {
            name,
            tag: identity.tag,
        }),
    }
}

#[must_use]
pub fn linux_packages(verified: &[Verified<'_>]) -> Vec<String> {
    verified
        .iter()
        .flat_map(|item| item.formula.linux_packages.iter().cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
