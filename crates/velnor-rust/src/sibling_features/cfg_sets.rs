// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

fn normalize_cfg(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_ascii_whitespace()).collect()
}

fn negated_cfg(raw: &str) -> Option<String> {
    let norm = normalize_cfg(raw);
    norm.strip_prefix("cfg(not(")
        .and_then(|rest| rest.strip_suffix("))"))
        .map(|inner| format!("cfg({inner})"))
}

fn cfgs_compatible(a: &str, b: &str) -> bool {
    let norm_a = normalize_cfg(a);
    let norm_b = normalize_cfg(b);
    negated_cfg(a).as_deref() != Some(norm_b.as_str())
        && negated_cfg(b).as_deref() != Some(norm_a.as_str())
}

pub(crate) fn consistent_cfg_sets(seed_cfg: &str, all_cfgs: &[String]) -> Vec<BTreeSet<String>> {
    let candidates: Vec<&str> = all_cfgs
        .iter()
        .map(String::as_str)
        .filter(|cfg| *cfg != seed_cfg && cfgs_compatible(seed_cfg, cfg))
        .collect();
    let mut initial = BTreeSet::new();
    initial.insert(seed_cfg.to_owned());
    let mut results = Vec::new();
    collect_maximal_cfg_sets(&candidates, 0, &mut initial, &mut results);
    results
}

fn collect_maximal_cfg_sets(
    candidates: &[&str],
    index: usize,
    current: &mut BTreeSet<String>,
    results: &mut Vec<BTreeSet<String>>,
) {
    if index == candidates.len() {
        let is_maximal = candidates.iter().all(|candidate| {
            current.contains(*candidate)
                || current
                    .iter()
                    .any(|chosen| !cfgs_compatible(chosen, candidate))
        });
        if is_maximal {
            results.push(current.clone());
        }
        return;
    }
    let candidate = candidates[index];
    let compatible_with_current = current
        .iter()
        .all(|chosen| cfgs_compatible(chosen, candidate));
    if compatible_with_current {
        current.insert(candidate.to_owned());
        collect_maximal_cfg_sets(candidates, index + 1, current, results);
        current.remove(candidate);
    }
    let conflicts_with_any = candidates
        .iter()
        .any(|other| !cfgs_compatible(candidate, other));
    if !compatible_with_current || conflicts_with_any {
        collect_maximal_cfg_sets(candidates, index + 1, current, results);
    }
}
