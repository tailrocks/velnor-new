// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod actions;
mod allow;
mod allow_entries;
mod env_forms;
mod fail_closed;
mod forms;
mod keywords;
mod mise_forms;
mod scanner;
mod toml_forms;
mod toolchain_forms;
mod unknown_forms;
mod verdict;
mod verdict_tests;

use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;
use std::process::Command;

use allow::{REQUIRED, UNSCANNED};
use allow_entries::ENTRIES;
use verdict::{Content, Expected, Rules, verdict};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const SAMPLES_WITHOUT_MISE: &[&str] = &[
    "homebrew-tap",
    "homebrew-tap-cask",
    "homebrew-tap-multi",
    "homebrew-tap-preview",
];

const FORMS: &[&str] = &[
    "RUSTUP_TOOLCHAIN",
    "VELNOR_MISE version",
    "VELNOR_MISE specifiers",
    "exec pin",
    "rustup toolchain install",
    "image tag",
    "mise.toml tool",
    "mise.lock version",
    "mise.lock specifier",
    "rust-toolchain channel",
    "mbx action toolchain",
    "mbx action version",
    "compiler identity",
    "mbx version constant",
];

fn tracked() -> Result<Vec<String>, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(ROOT)
        .output()?;
    if !output.status.success() {
        return Err("git ls-files failed".into());
    }
    Ok(String::from_utf8(output.stdout)?
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

fn read_toml(path: &Path) -> Result<Option<toml::Table>, Box<dyn Error>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.parse()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn policy_value<'a>(
    policy: &'a toml::Table,
    keys: &[&str],
) -> Result<&'a toml::Value, Box<dyn Error>> {
    let (first, rest) = keys.split_first().ok_or("no policy key")?;
    let mut value = policy.get(*first);
    for key in rest {
        value = value.and_then(|table| table.get(*key));
    }
    value.ok_or_else(|| format!("version-policy.toml has no {}", keys.join(".")).into())
}

fn policy_str<'a>(policy: &'a toml::Table, keys: &[&str]) -> Result<&'a str, Box<dyn Error>> {
    policy_value(policy, keys)?
        .as_str()
        .ok_or_else(|| format!("version-policy.toml {} is not a string", keys.join(".")).into())
}

impl Expected {
    fn read() -> Result<Self, Box<dyn Error>> {
        let root = Path::new(ROOT);
        let policy = read_toml(&root.join(".velnor/version-policy.toml"))?
            .ok_or("version-policy.toml is missing")?;
        let action = ["exemptions", "mbx-action-release"];
        let exempt_samples = policy_value(&policy, &[action[0], action[1], "samples"])?
            .as_array()
            .ok_or("exemptions.mbx-action-release.samples is not a list")?
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut samples = BTreeSet::new();
        for entry in std::fs::read_dir(root.join("generator/samples"))? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if !name.starts_with(".velnor-gen-") {
                samples.insert(name);
            }
        }
        Ok(Self {
            rust: policy_str(&policy, &["tools", "rust"])?.to_owned(),
            mbx: policy_str(&policy, &["tools", "mr-boxington"])?.to_owned(),
            owned_rust: policy_str(&policy, &["exemptions", "owned-tool-bootstrap", "rust"])?
                .to_owned(),
            owned_mbx: policy_str(&policy, &["exemptions", "owned-tool-bootstrap", "version"])?
                .to_owned(),
            exempt_mbx: policy_str(&policy, &[action[0], action[1], "version"])?.to_owned(),
            exempt_samples,
            samples,
        })
    }
}

fn content(path: &str) -> Content {
    let file = Path::new(ROOT).join(path);
    if !std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file()) {
        return Content::NotRegular;
    }
    match std::fs::read(&file) {
        Ok(bytes) => String::from_utf8(bytes).map_or(Content::NotUtf8, Content::Text),
        Err(error) => Content::Unreadable(error.to_string()),
    }
}

#[test]
fn every_tracked_rust_and_mbx_pin_matches_the_version_policy() -> Result<(), Box<dyn Error>> {
    let expected = Expected::read()?;
    let files: Vec<(String, Content)> = tracked()?
        .into_iter()
        .map(|path| {
            let content = content(&path);
            (path, content)
        })
        .collect();
    let rules = Rules {
        entries: ENTRIES,
        unscanned: UNSCANNED,
        required: REQUIRED,
        forms: FORMS,
        samples_without_mise: SAMPLES_WITHOUT_MISE,
    };
    let problems = verdict(&expected, &rules, &files);
    assert!(
        problems.is_empty(),
        "{} problems with rust or mr-boxington pins against .velnor/version-policy.toml:\n{}",
        problems.len(),
        problems.join("\n")
    );
    Ok(())
}
