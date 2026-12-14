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

fn target_os(norm: &str) -> Option<&str> {
    norm.strip_prefix("cfg(target_os=\"")
        .and_then(|rest| rest.strip_suffix("\")"))
}

fn target_family(norm: &str) -> Option<&str> {
    if norm == "cfg(unix)" || norm == "cfg(windows)" {
        return Some(&norm[4..norm.len() - 1]);
    }
    norm.strip_prefix("cfg(target_family=\"")
        .and_then(|rest| rest.strip_suffix("\")"))
}

fn family_of(norm: &str) -> Option<&'static str> {
    if let Some(family) = target_family(norm) {
        return match family {
            "unix" => Some("unix"),
            "windows" => Some("windows"),
            _ => None,
        };
    }
    match target_os(norm)? {
        "windows" => Some("windows"),
        "linux" | "android" | "macos" | "ios" | "freebsd" | "dragonfly" | "netbsd" | "openbsd"
        | "solaris" | "illumos" | "aix" | "hurd" | "nto" => Some("unix"),
        _ => None,
    }
}

fn implies(specific: &str, general: &str) -> bool {
    let specific = normalize_cfg(specific);
    let general = normalize_cfg(general);
    if specific == general {
        return true;
    }
    let Some(family) = family_of(&general) else {
        return false;
    };
    family_of(&specific) == Some(family) && target_os(&general).is_none()
}

fn cfgs_compatible(a: &str, b: &str) -> bool {
    let norm_a = normalize_cfg(a);
    let norm_b = normalize_cfg(b);
    if negated_cfg(a).is_some_and(|inner| implies(b, &inner))
        || negated_cfg(b).is_some_and(|inner| implies(a, &inner))
    {
        return false;
    }
    if let (Some(left), Some(right)) = (target_os(&norm_a), target_os(&norm_b))
        && left != right
    {
        return false;
    }
    !matches!(
        (family_of(&norm_a), family_of(&norm_b)),
        (Some(left), Some(right)) if left != right
    )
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
