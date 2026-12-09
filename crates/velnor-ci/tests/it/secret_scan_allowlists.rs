// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    allowlists: Vec<Allowlist>,
}

#[derive(Deserialize)]
struct Allowlist {
    #[serde(default, rename = "targetRules")]
    target_rules: Vec<String>,
    #[serde(default)]
    condition: String,
    #[serde(default, rename = "regexTarget")]
    regex_target: String,
    #[serde(default)]
    paths: BTreeSet<String>,
    #[serde(default)]
    regexes: BTreeSet<String>,
}

type KeyAllowlist = (String, String, BTreeSet<String>, BTreeSet<String>);

fn key_allowlists(text: &str) -> BTreeSet<KeyAllowlist> {
    let config: Config = toml::from_str(text).unwrap_or_else(|e| unreachable!("{e}"));
    config
        .allowlists
        .into_iter()
        .filter(|entry| entry.target_rules.iter().any(|rule| rule == "private-key"))
        .map(|entry| {
            (
                entry.condition,
                entry.regex_target,
                entry.paths,
                entry.regexes,
            )
        })
        .collect()
}

fn read(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::read_to_string(root.join(name)).unwrap_or_else(|e| unreachable!("{name}: {e}"))
}

#[test]
fn gitleaks_and_betterleaks_allow_the_same_private_key_blobs() {
    let gitleaks = key_allowlists(&read(".gitleaks.toml"));
    let betterleaks = key_allowlists(&read(".betterleaks.toml"));
    assert!(!gitleaks.is_empty());
    assert_eq!(gitleaks, betterleaks);
}

#[test]
fn a_private_key_entry_missing_from_one_scanner_config_is_reported() {
    let gitleaks = read(".gitleaks.toml");
    let marker = "[[allowlists]]\ndescription = \"historical blob";
    let (kept, _) = gitleaks
        .split_once(marker)
        .unwrap_or_else(|| unreachable!("the historical entry is missing"));
    assert_ne!(key_allowlists(&gitleaks), key_allowlists(kept));
}
