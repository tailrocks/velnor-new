// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod change;
mod error;
mod proposal;
pub use proposal::PullRequestEvent;
mod record;
mod resolver;
mod tree;

use std::collections::{BTreeMap, BTreeSet};

use velnor_release::homebrew::{Existing, FormulaVersion, parse_release_urls};
use velnor_release::{FormulaConfig, FormulaName, HomebrewConfig, TapRepo};

pub use self::change::{Change, ChangeKind, parse_changes};
pub use self::error::HomebrewVerifyError;
pub use self::proposal::{check_proposal, same_repository_head};
pub use self::record::{DetectRow, detect_rows};
use self::resolver::{FORMULA_ROOT, under};
pub use self::resolver::{
    check_case_collisions, check_layout, is_resolver_path, rename_file_paths, rename_keys,
};
pub use self::tree::{EntryKind, Tree};
use crate::homebrew::{
    AttestationVerifier, Limits, Outcome, TapSource, UpdateError, UpdateMode, update_formula,
};

const FORMULA_DIRECTORY: &str = "Formula";
const GUARDED_ROOTS: [&str; 2] = [".velnor/", ".github/"];
const ALLOWED_FILES: [&str; 3] = ["README.md", "LICENSE", ".gitignore"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub formulas: BTreeMap<FormulaName, ChangeKind>,
    pub guarded: BTreeSet<String>,
}

fn formula_name(path: &str) -> Result<Option<FormulaName>, HomebrewVerifyError> {
    if path.eq_ignore_ascii_case(FORMULA_DIRECTORY) {
        return Err(HomebrewVerifyError::NotRegularFile {
            path: path.to_owned(),
        });
    }
    if !under(path, FORMULA_ROOT) {
        return Ok(None);
    }
    path.strip_prefix(FORMULA_DIRECTORY)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix(".rb"))
        .and_then(|name| FormulaName::parse(name).ok())
        .map(Some)
        .ok_or_else(|| HomebrewVerifyError::UnexpectedChange {
            path: path.to_owned(),
        })
}

fn allowed_elsewhere(path: &str) -> bool {
    GUARDED_ROOTS.iter().any(|root| path.starts_with(root))
        || ALLOWED_FILES.contains(&path)
        || (path.starts_with("docs/") && path.to_ascii_lowercase().strip_suffix(".rb").is_none())
}

pub fn classify(changes: &[Change]) -> Result<Classification, HomebrewVerifyError> {
    let mut formulas = BTreeMap::new();
    let mut others = Vec::new();
    for change in changes {
        match formula_name(&change.path)? {
            Some(name) => {
                formulas.insert(name, change.kind);
            }
            None => others.push(change),
        }
    }
    let mut guarded = BTreeSet::new();
    for change in others {
        if is_resolver_path(&change.path) {
            return Err(HomebrewVerifyError::ResolverChange {
                path: change.path.clone(),
            });
        }
        if !allowed_elsewhere(&change.path) {
            return Err(HomebrewVerifyError::UnexpectedChange {
                path: change.path.clone(),
            });
        }
        if GUARDED_ROOTS
            .iter()
            .any(|root| change.path.starts_with(root))
        {
            guarded.insert(change.path.clone());
        }
    }
    Ok(Classification { formulas, guarded })
}

impl Classification {
    pub fn check_regular(&self, tree: &Tree) -> Result<(), HomebrewVerifyError> {
        for (name, kind) in &self.formulas {
            let path = format!("{FORMULA_DIRECTORY}/{name}.rb");
            if *kind != ChangeKind::Deleted
                && !matches!(
                    tree.get(&path),
                    Some(EntryKind::File | EntryKind::Executable)
                )
            {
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
    pub version: FormulaVersion,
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
        error: Box::new(error),
    };
    let identity = parse_release_urls(head, formula).map_err(|error| wrap(error.into()))?;
    let existing = match base {
        None => Existing::Absent,
        Some(text) => Existing::classify(text, formula).map_err(|error| wrap(error.into()))?,
    };
    let report = update_formula(
        formula,
        tap,
        UpdateMode::Verify(&identity.tag),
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
