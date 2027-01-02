// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Input and non-input glob rules of `.velnor/rust-ci.toml`.

use serde::Deserialize;
use velnor_model::{InputRule, PackageName, PathGlob, RepoPath};

use crate::config_glob::unsupported_glob;
use crate::error::Reason;
use crate::shape::parse_shape;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawInput {
    pub(crate) glob: String,
    pub(crate) packages: Vec<String>,
}

type ParsedRules = (Vec<PathGlob>, Vec<InputRule>, Option<velnor_model::Shape>);

pub(crate) fn rules_and_shape(
    non_inputs: Vec<String>,
    inputs: Vec<RawInput>,
    shape: Option<&str>,
) -> Result<ParsedRules, Reason> {
    let (non_inputs, inputs) = rules(non_inputs, inputs)?;
    Ok((non_inputs, inputs, parse_shape(shape)?))
}

fn rules(
    non_inputs: Vec<String>,
    inputs: Vec<RawInput>,
) -> Result<(Vec<PathGlob>, Vec<InputRule>), Reason> {
    let non_inputs = non_inputs
        .into_iter()
        .map(|entry| rule_glob("non_inputs", entry))
        .collect::<Result<Vec<_>, _>>()?;
    let inputs = inputs
        .into_iter()
        .map(|input| {
            let glob = rule_glob("inputs", input.glob)?;
            let packages = input
                .packages
                .into_iter()
                .map(|package| {
                    PackageName::new(package.clone()).map_err(|_| Reason::InvalidValue {
                        key: "inputs.packages",
                        value: package,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if packages.is_empty() {
                return Err(Reason::InvalidValue {
                    key: "inputs.packages",
                    value: glob.to_string(),
                });
            }
            Ok(InputRule { glob, packages })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for non_input in &non_inputs {
        if let Some(input) = inputs.iter().find(|input| overlaps(non_input, &input.glob)) {
            return Err(Reason::OverlappingRules {
                non_input: non_input.clone(),
                input: input.glob.clone(),
            });
        }
    }
    Ok((non_inputs, inputs))
}

const ANY_SEGMENT: &str = "*";
const REST: &str = "**";

pub(crate) fn rule_glob(key: &'static str, entry: String) -> Result<PathGlob, Reason> {
    let invalid = |value: String| Reason::InvalidValue { key, value };
    unsupported_glob(key, &entry)?;
    let (segments, _) = shape(&entry);
    let grammatical = segments
        .iter()
        .all(|segment| *segment == ANY_SEGMENT || !segment.contains('*'));
    if !grammatical {
        return Err(invalid(entry));
    }
    PathGlob::new(entry.clone()).map_err(|_| invalid(entry))
}

fn shape(glob: &str) -> (Vec<&str>, bool) {
    let mut segments: Vec<&str> = glob.split('/').collect();
    let open = segments.len() > 1 && segments.last() == Some(&REST);
    if open {
        segments.pop();
    }
    (segments, open)
}

pub(crate) fn rule_matches(glob: &PathGlob, path: &RepoPath) -> bool {
    let (pattern, open) = shape(glob.as_str());
    let segments: Vec<&str> = path.as_str().split('/').collect();
    let length_fits = if open {
        segments.len() > pattern.len()
    } else {
        segments.len() == pattern.len()
    };
    length_fits
        && pattern
            .iter()
            .zip(&segments)
            .all(|(want, got)| want == got || *want == ANY_SEGMENT)
}

fn overlaps(left: &PathGlob, right: &PathGlob) -> bool {
    let (left, left_open) = shape(left.as_str());
    let (right, right_open) = shape(right.as_str());
    let agree = left
        .iter()
        .zip(&right)
        .all(|(a, b)| a == b || *a == ANY_SEGMENT || *b == ANY_SEGMENT);
    agree
        && match (left_open, right_open) {
            (true, true) => true,
            (true, false) => right.len() > left.len(),
            (false, true) => left.len() > right.len(),
            (false, false) => left.len() == right.len(),
        }
}
