// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;

use crate::job_trust_boundary_ordered_classes::ORDERED_VIOLATION;
use crate::job_trust_boundary_ordered_table::{classes, class_matches};

fn split(violation: &str) -> Option<(&str, String)> {
    let rest = violation.strip_suffix(ORDERED_VIOLATION)?.strip_suffix(' ')?;
    let (job, name) = rest.split_once(": ")?;
    Some((job, serde_json::from_str::<String>(name).ok()?))
}

pub(crate) fn without_ordering(found: Vec<String>) -> Vec<String> {
    found.into_iter().filter(|violation| !violation.ends_with(ORDERED_VIOLATION)).collect()
}

pub(crate) fn unlisted(rel: &str, text: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    unclassified(rel, text, crate::job_trust_boundary::violations(text)?, &mut BTreeSet::new())
}

pub(crate) fn unclassified(
    rel: &str,
    text: &str,
    found: Vec<String>,
    needed: &mut BTreeSet<usize>,
) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let workflow: Value = crate::yaml_tree::document(text)?;
    let mut remaining = Vec::new();
    for violation in found {
        let Some((job, name)) = split(&violation) else {
            remaining.push(violation);
            continue;
        };
        let steps: Vec<&Value> = workflow["jobs"][job]["steps"]
            .as_array()
            .map_or(Vec::new(), |steps| steps.iter().filter(|step| step["name"] == name.as_str()).collect());
        let matches: Vec<Vec<usize>> = steps
            .iter()
            .map(|step| classes().enumerate().filter(|(_, class)| class_matches(class, rel, step)).map(|(index, _)| index).collect())
            .collect();
        if steps.is_empty() || matches.iter().any(Vec::is_empty) {
            remaining.push(violation);
        } else {
            needed.extend(matches.iter().filter(|found| found.len() == 1).map(|found| found[0]));
        }
    }
    Ok(remaining)
}
