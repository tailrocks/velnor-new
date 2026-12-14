// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeSet, VecDeque};

use super::error_cask::CaskProblem;
use super::{
    CaskConfig, ContentProblem, FormulaConfig, FormulaName, HomebrewConfig, HomebrewError,
    HomebrewTarget,
};

fn parse_conflict_list(
    subject: &FormulaName,
    raw: Vec<String>,
    on_self: impl Fn() -> HomebrewError,
    on_duplicate: impl Fn(String) -> HomebrewError,
) -> Result<Vec<FormulaName>, HomebrewError> {
    let mut seen = BTreeSet::new();
    let mut peers = Vec::with_capacity(raw.len());
    for entry in raw {
        let peer = FormulaName::parse(&entry)?;
        if peer == *subject {
            return Err(on_self());
        }
        if !seen.insert(peer.clone()) {
            return Err(on_duplicate(entry));
        }
        peers.push(peer);
    }
    Ok(peers)
}

pub(super) fn parse_formula_conflicts(
    formula: &FormulaName,
    raw: Vec<String>,
) -> Result<Vec<FormulaName>, HomebrewError> {
    parse_conflict_list(
        formula,
        raw,
        || HomebrewError::content(formula.as_str(), ContentProblem::SelfConflict),
        |other| {
            HomebrewError::content(
                formula.as_str(),
                ContentProblem::DuplicateConflict { other },
            )
        },
    )
}

pub(super) fn parse_cask_conflicts(
    cask: &FormulaName,
    raw: Vec<String>,
) -> Result<Vec<FormulaName>, HomebrewError> {
    parse_conflict_list(
        cask,
        raw,
        || HomebrewError::cask(cask.as_str(), CaskProblem::SelfConflict),
        |other| HomebrewError::cask(cask.as_str(), CaskProblem::DuplicateConflict { other }),
    )
}

pub(super) fn check_reciprocity(formulas: &[FormulaConfig]) -> Result<(), HomebrewError> {
    for formula in formulas {
        for peer in &formula.conflicts_with {
            let Some(other) = formulas.iter().find(|candidate| candidate.name == *peer) else {
                return Err(HomebrewError::content(
                    formula.name.as_str(),
                    ContentProblem::UnknownConflict {
                        other: peer.to_string(),
                    },
                ));
            };
            if !other.conflicts_with.contains(&formula.name) {
                return Err(HomebrewError::content(
                    other.name.as_str(),
                    ContentProblem::MissingConflict {
                        missing: formula.name.to_string(),
                    },
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn check_cask_reciprocity(
    casks: &[CaskConfig],
    formulas: &[FormulaConfig],
) -> Result<(), HomebrewError> {
    for cask in casks {
        for peer in &cask.conflicts_with {
            let Some(other) = casks.iter().find(|candidate| candidate.name == *peer) else {
                let problem = if formulas.iter().any(|formula| formula.name == *peer) {
                    CaskProblem::FormulaConflict {
                        other: peer.to_string(),
                    }
                } else {
                    CaskProblem::UnknownConflict {
                        other: peer.to_string(),
                    }
                };
                return Err(HomebrewError::cask(cask.name.as_str(), problem));
            };
            if !other.conflicts_with.contains(&cask.name) {
                return Err(HomebrewError::cask(
                    other.name.as_str(),
                    CaskProblem::MissingConflict {
                        missing: cask.name.to_string(),
                    },
                ));
            }
        }
    }
    Ok(())
}

fn component_of<'a, T: HomebrewTarget>(
    items: &'a [T],
    conflicts: impl Fn(&'a T) -> &'a [FormulaName],
    root: &FormulaName,
) -> Vec<&'a T> {
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(root);
    queue.push_back(root);
    while let Some(current) = queue.pop_front() {
        for item in items {
            let peers = conflicts(item);
            if item.name() == current {
                for peer in peers {
                    if visited.insert(peer) {
                        queue.push_back(peer);
                    }
                }
            } else if peers.contains(current) && visited.insert(item.name()) {
                queue.push_back(item.name());
            }
        }
    }
    items
        .iter()
        .filter(|item| item.name() != root && visited.contains(item.name()))
        .collect()
}

impl HomebrewConfig {
    #[must_use]
    pub fn conflict_component(&self, root: &FormulaName) -> Vec<&FormulaConfig> {
        component_of(&self.formulas, |formula| &formula.conflicts_with, root)
    }

    #[must_use]
    pub fn cask_conflict_component(&self, root: &FormulaName) -> Vec<&CaskConfig> {
        component_of(&self.casks, |cask| &cask.conflicts_with, root)
    }
}
