// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeSet, VecDeque};

use super::{ContentProblem, FormulaConfig, FormulaName, HomebrewConfig, HomebrewError};

pub(super) fn parse_formula_conflicts(
    formula: &FormulaName,
    raw: Vec<String>,
) -> Result<Vec<FormulaName>, HomebrewError> {
    let mut seen = BTreeSet::new();
    let mut peers = Vec::with_capacity(raw.len());
    for entry in raw {
        let peer = FormulaName::parse(&entry)?;
        if peer == *formula {
            return Err(HomebrewError::content(
                formula.as_str(),
                ContentProblem::SelfConflict,
            ));
        }
        if !seen.insert(peer.clone()) {
            return Err(HomebrewError::content(
                formula.as_str(),
                ContentProblem::DuplicateConflict { other: entry },
            ));
        }
        peers.push(peer);
    }
    Ok(peers)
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

impl HomebrewConfig {
    #[must_use]
    pub fn conflict_component(&self, root: &FormulaName) -> Vec<&FormulaConfig> {
        let mut visited = BTreeSet::new();
        let mut queue = VecDeque::new();
        visited.insert(root);
        queue.push_back(root);
        while let Some(current) = queue.pop_front() {
            for formula in &self.formulas {
                if formula.name == *current {
                    for peer in &formula.conflicts_with {
                        if visited.insert(peer) {
                            queue.push_back(peer);
                        }
                    }
                } else if formula.conflicts_with.contains(current) && visited.insert(&formula.name)
                {
                    queue.push_back(&formula.name);
                }
            }
        }
        self.formulas
            .iter()
            .filter(|formula| formula.name != *root && visited.contains(&formula.name))
            .collect()
    }
}
