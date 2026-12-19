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

use velnor_release::homebrew::{
    Existing, FormulaVersion, parse_cask_release_urls, parse_release_urls,
};
use velnor_release::{CaskConfig, FormulaConfig, FormulaName, HomebrewConfig, TapRepo};

pub use self::change::{Change, ChangeKind, parse_changes};
pub use self::error::{HomebrewVerifyError, ItemKind};
pub use self::proposal::{check_proposal, same_repository_head};
pub use self::record::{DetectKind, DetectRow, detect_cask_rows, detect_rows};
use self::resolver::{CASK_ROOT, FORMULA_ROOT, under};
pub use self::resolver::{
    check_case_collisions, check_cask_layout, check_layout, is_resolver_path, rename_file_paths,
    rename_keys,
};
pub use self::tree::{EntryKind, Tree};
use crate::homebrew::{
    AttestationVerifier, Limits, Outcome, TapSource, UpdateError, UpdateMode, update_cask,
    update_formula,
};

const FORMULA_DIRECTORY: &str = "Formula";
const CASK_DIRECTORY: &str = "Casks";
const GUARDED_ROOTS: [&str; 2] = [".velnor/", ".github/"];
const GUARDED_FILES: [&str; 2] = ["mise.toml", "mise.lock"];
const ALLOWED_FILES: [&str; 3] = ["README.md", "LICENSE", ".gitignore"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classification {
    pub formulas: BTreeMap<FormulaName, ChangeKind>,
    pub casks: BTreeMap<FormulaName, ChangeKind>,
    pub guarded: BTreeSet<String>,
}

fn entry_name(
    path: &str,
    directory: &str,
    root: &str,
) -> Result<Option<FormulaName>, HomebrewVerifyError> {
    if path.eq_ignore_ascii_case(directory) {
        return Err(HomebrewVerifyError::NotRegularFile {
            path: path.to_owned(),
        });
    }
    if !under(path, root) {
        return Ok(None);
    }
    path.strip_prefix(directory)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix(".rb"))
        .and_then(|name| FormulaName::parse(name).ok())
        .map(Some)
        .ok_or_else(|| HomebrewVerifyError::UnexpectedChange {
            path: path.to_owned(),
        })
}

fn is_guarded(path: &str) -> bool {
    GUARDED_ROOTS.iter().any(|root| path.starts_with(root)) || GUARDED_FILES.contains(&path)
}

fn allowed_elsewhere(path: &str) -> bool {
    is_guarded(path)
        || ALLOWED_FILES.contains(&path)
        || (path.starts_with("docs/") && path.to_ascii_lowercase().strip_suffix(".rb").is_none())
}

pub fn classify(changes: &[Change]) -> Result<Classification, HomebrewVerifyError> {
    let mut formulas = BTreeMap::new();
    let mut casks = BTreeMap::new();
    let mut others = Vec::new();
    for change in changes {
        if let Some(name) = entry_name(&change.path, FORMULA_DIRECTORY, FORMULA_ROOT)? {
            formulas.insert(name, change.kind);
        } else if let Some(name) = entry_name(&change.path, CASK_DIRECTORY, CASK_ROOT)? {
            casks.insert(name, change.kind);
        } else {
            others.push(change);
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
        if is_guarded(&change.path) {
            guarded.insert(change.path.clone());
        }
    }
    Ok(Classification {
        formulas,
        casks,
        guarded,
    })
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
        for (name, kind) in &self.casks {
            let path = format!("{CASK_DIRECTORY}/{name}.rb");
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

#[derive(Debug, PartialEq, Eq)]
pub struct Admitted<'a> {
    pub formulas: Vec<&'a FormulaConfig>,
    pub casks: Vec<&'a CaskConfig>,
}

pub fn admit<'a>(
    classification: &Classification,
    config: &'a HomebrewConfig,
    gated_formulas: &BTreeSet<FormulaName>,
    gated_casks: &BTreeSet<FormulaName>,
) -> Result<Admitted<'a>, HomebrewVerifyError> {
    if let Some(path) = classification.guarded.iter().next() {
        if let Some(name) = classification.formulas.keys().next() {
            return Err(HomebrewVerifyError::CoChange {
                path: path.clone(),
                kind: ItemKind::Formula,
                name: name.to_string(),
            });
        }
        if let Some(name) = classification.casks.keys().next() {
            return Err(HomebrewVerifyError::CoChange {
                path: path.clone(),
                kind: ItemKind::Cask,
                name: name.to_string(),
            });
        }
    }
    let mut formulas = Vec::new();
    for (name, kind) in &classification.formulas {
        let listed = config.formulas.iter().find(|formula| formula.name == *name);
        let label = name.to_string();
        match (kind, listed) {
            (ChangeKind::Deleted, Some(_)) => {
                return Err(HomebrewVerifyError::ListedFormulaDeleted { name: label });
            }
            (ChangeKind::Deleted, None) => {}
            (_, None) => {
                return Err(HomebrewVerifyError::NotListed {
                    kind: ItemKind::Formula,
                    name: label,
                });
            }
            (_, Some(_)) if !gated_formulas.contains(name) => {
                return Err(HomebrewVerifyError::NotGated {
                    kind: ItemKind::Formula,
                    name: label,
                });
            }
            (_, Some(formula)) => formulas.push(formula),
        }
    }
    let mut casks = Vec::new();
    for (name, kind) in &classification.casks {
        let listed = config.casks.iter().find(|cask| cask.name == *name);
        let label = name.to_string();
        match (kind, listed) {
            (ChangeKind::Deleted, Some(_)) => {
                return Err(HomebrewVerifyError::ListedCaskDeleted { name: label });
            }
            (ChangeKind::Deleted, None) => {}
            (_, None) => {
                return Err(HomebrewVerifyError::NotListed {
                    kind: ItemKind::Cask,
                    name: label,
                });
            }
            (_, Some(_)) if !gated_casks.contains(name) => {
                return Err(HomebrewVerifyError::NotGated {
                    kind: ItemKind::Cask,
                    name: label,
                });
            }
            (_, Some(cask)) => casks.push(cask),
        }
    }
    Ok(Admitted { formulas, casks })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified<'a> {
    pub formula: &'a FormulaConfig,
    pub text: String,
    pub version: FormulaVersion,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedCask<'a> {
    pub cask: &'a CaskConfig,
    pub text: String,
    pub version: FormulaVersion,
    pub tag: String,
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
            kind: ItemKind::Formula,
            name,
            tag: identity.tag,
        }),
        _ => Err(HomebrewVerifyError::NothingNew {
            kind: ItemKind::Formula,
            name,
            tag: identity.tag,
        }),
    }
}

pub fn verify_cask<'a>(
    cask: &'a CaskConfig,
    tap: &TapRepo,
    base: Option<&str>,
    head: &str,
    source: &dyn TapSource,
    verifier: &dyn AttestationVerifier,
) -> Result<VerifiedCask<'a>, HomebrewVerifyError> {
    let name = cask.name.to_string();
    let wrap = |error: UpdateError| HomebrewVerifyError::Update {
        name: name.clone(),
        error: Box::new(error),
    };
    let identity = parse_cask_release_urls(head, cask).map_err(|error| wrap(error.into()))?;
    let existing = match base {
        None => Existing::Absent,
        Some(text) => Existing::classify_cask(text, cask).map_err(|error| wrap(error.into()))?,
    };
    let report = update_cask(
        cask,
        tap,
        UpdateMode::Verify(&identity.tag),
        &existing,
        source,
        verifier,
        &Limits::RELEASE,
    )
    .map_err(wrap)?;
    match report.outcome {
        Outcome::Updated(updated) if updated.text == head => Ok(VerifiedCask {
            cask,
            text: updated.text,
            version: updated.version,
            tag: identity.tag,
        }),
        Outcome::Updated(_) => Err(HomebrewVerifyError::Differs {
            kind: ItemKind::Cask,
            name,
            tag: identity.tag,
        }),
        _ => Err(HomebrewVerifyError::NothingNew {
            kind: ItemKind::Cask,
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
