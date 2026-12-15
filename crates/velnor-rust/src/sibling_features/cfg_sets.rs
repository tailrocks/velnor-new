// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::RepoPath;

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

pub(crate) fn manifest_target_cfgs(
    manifests: &BTreeMap<&RepoPath, toml::Table>,
) -> BTreeSet<String> {
    const SECTIONS: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];
    let mut cfgs = BTreeSet::new();
    for manifest in manifests.values() {
        let mut aliases = BTreeSet::new();
        for member in manifest
            .get("features")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::values)
            .filter_map(toml::Value::as_array)
            .flatten()
            .filter_map(toml::Value::as_str)
        {
            if let Some((alias, _)) = member.split_once('/') {
                aliases.insert(alias.trim_end_matches('?'));
            }
        }
        for (cfg, target) in manifest
            .get("target")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::iter)
            .filter_map(|(cfg, target)| target.as_table().map(|target| (cfg, target)))
        {
            if SECTIONS.iter().any(|section| {
                target
                    .get(*section)
                    .and_then(toml::Value::as_table)
                    .is_some_and(|dependencies| {
                        dependencies
                            .keys()
                            .any(|alias| aliases.contains(alias.as_str()))
                    })
            }) {
                cfgs.insert(cfg.clone());
            }
        }
    }
    cfgs
}

pub(crate) fn find_consistent_cfg_set<T>(
    seed_cfg: &str,
    all_cfgs: &[String],
    mut accept: impl FnMut(&BTreeSet<String>) -> Option<T>,
) -> Option<T> {
    let candidates: Vec<&str> = all_cfgs
        .iter()
        .map(String::as_str)
        .filter(|cfg| *cfg != seed_cfg && cfgs_compatible(seed_cfg, cfg))
        .collect();
    let mut initial = BTreeSet::new();
    initial.insert(seed_cfg.to_owned());
    find_maximal_cfg_set(&candidates, 0, &mut initial, &mut accept)
}

fn find_maximal_cfg_set<T>(
    candidates: &[&str],
    index: usize,
    current: &mut BTreeSet<String>,
    accept: &mut impl FnMut(&BTreeSet<String>) -> Option<T>,
) -> Option<T> {
    if index == candidates.len() {
        let is_maximal = candidates.iter().all(|candidate| {
            current.contains(*candidate)
                || current
                    .iter()
                    .any(|chosen| !cfgs_compatible(chosen, candidate))
        });
        return if is_maximal { accept(current) } else { None };
    }
    let candidate = candidates[index];
    let compatible_with_current = current
        .iter()
        .all(|chosen| cfgs_compatible(chosen, candidate));
    if compatible_with_current {
        current.insert(candidate.to_owned());
        if let Some(found) = find_maximal_cfg_set(candidates, index + 1, current, accept) {
            return Some(found);
        }
        current.remove(candidate);
    }
    let conflicts_with_any = candidates
        .iter()
        .any(|other| !cfgs_compatible(candidate, other));
    if !compatible_with_current || conflicts_with_any {
        return find_maximal_cfg_set(candidates, index + 1, current, accept);
    }
    None
}
