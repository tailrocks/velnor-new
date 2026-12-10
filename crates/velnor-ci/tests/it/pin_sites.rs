// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod forms;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;
use std::process::Command;

use forms::{Site, Tool, text_sites, toml_sites};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const HISTORICAL: &[(&str, &str)] = &[
    (
        "crates/velnor-ci/tests/it/",
        "parser and fetch tests feed older toolchains and recorded run logs as arbitrary input",
    ),
    (
        "crates/velnor-gen/tests/it/",
        "generator tests feed older pins to the renderer as input and assert the rendered text",
    ),
    (
        "docs/implemented/evidence/",
        "frozen run evidence quotes the pins of the day it was taken",
    ),
    (
        "docs/research/",
        "research records quote the pins of the experiment they describe",
    ),
    (
        "docs/reviews/",
        "review records quote the pins of the change they reviewed",
    ),
    (
        "docs/implemented/cache-measurements.md",
        "a measurement record of one dated run",
    ),
    (
        "generator/samples/velnor-new/view/crates/",
        "snapshot copy of the crates, whose tests are allowlisted above",
    ),
    (
        "scripts/owned_mise_qualification.py",
        "qualification tuple: the owned-tool build is qualified against one exact toolchain",
    ),
    (
        "scripts/owned_tool_source.py",
        "qualification tuple: the bootstrap toolchain of the owned-tool build",
    ),
    (
        "scripts/test_owned_tool_build.py",
        "fixture for the owned-tool build with an arbitrary older mr-boxington",
    ),
];

const SAMPLES_WITHOUT_MISE: &[&str] = &["homebrew-tap"];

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
];

type Semver = (u64, u64, u64);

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

fn parse_semver(version: &str) -> Result<Semver, Box<dyn Error>> {
    let parts = version
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    match parts.as_slice() {
        [major, minor, patch] => Ok((*major, *minor, *patch)),
        _ => Err(format!("{version} is not X.Y.Z").into()),
    }
}

fn policy_str<'a>(policy: &'a toml::Table, keys: &[&str]) -> Result<&'a str, Box<dyn Error>> {
    let (first, rest) = keys.split_first().ok_or("no policy key")?;
    let mut value = policy.get(*first);
    for key in rest {
        value = value.and_then(|table| table.get(*key));
    }
    value
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("version-policy.toml has no {}", keys.join(".")).into())
}

struct Expected {
    rust: String,
    mbx: String,
    by_sample: BTreeMap<String, String>,
}

impl Expected {
    fn new() -> Result<Self, Box<dyn Error>> {
        let root = Path::new(ROOT);
        let policy = read_toml(&root.join(".velnor/version-policy.toml"))?
            .ok_or("version-policy.toml is missing")?;
        let rust = policy_str(&policy, &["tools", "rust"])?.to_owned();
        let mbx = policy_str(&policy, &["tools", "mr-boxington"])?.to_owned();
        let exemption = ["exemptions", "mbx-action-release"];
        let exempt_version = policy_str(&policy, &[exemption[0], exemption[1], "version"])?;
        let exempt_remote = policy_str(&policy, &[exemption[0], exemption[1], "mbx_remote"])?;
        let below = parse_semver(policy_str(
            &policy,
            &[exemption[0], exemption[1], "below_helper"],
        )?)?;
        let mut by_sample = BTreeMap::new();
        for entry in std::fs::read_dir(root.join("generator/samples"))? {
            let sample = entry?.path();
            let name = entry_name(&sample);
            if name.starts_with(".velnor-gen-") {
                continue;
            }
            let view = sample.join("view/.velnor");
            let remote = read_toml(&view.join("rust-ci.toml"))?.and_then(|config| {
                config
                    .get("cache")?
                    .get("mbx_remote")?
                    .as_str()
                    .map(str::to_owned)
            });
            let helper = match read_toml(&view.join("rust-ci.lock"))? {
                Some(lock) => Some(parse_semver(policy_str(&lock, &["version"])?)?),
                None => None,
            };
            let exempt = remote.as_deref() == Some(exempt_remote)
                && helper.is_none_or(|helper| helper < below);
            let want = if exempt { exempt_version } else { mbx.as_str() };
            by_sample.insert(name, want.to_owned());
        }
        Ok(Self {
            rust,
            mbx,
            by_sample,
        })
    }

    fn value(&self, path: &str, tool: Tool) -> &str {
        match tool {
            Tool::Rust => &self.rust,
            Tool::Mbx => path
                .strip_prefix("generator/samples/")
                .and_then(|rest| rest.split_once('/'))
                .and_then(|(name, _)| self.by_sample.get(name))
                .map_or(&self.mbx, |value| value),
        }
    }
}

fn entry_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn sample_mise(path: &str) -> Option<&str> {
    path.strip_prefix("generator/samples/")?
        .strip_suffix("/view/mise.toml")
        .filter(|name| !name.contains('/'))
}

fn describe(sites: &[(&Site, &str)]) -> String {
    sites
        .iter()
        .map(|(site, expected)| {
            format!(
                "{}:{} {} pins {} (policy {expected})",
                site.line,
                site.form,
                site.tool.name(),
                site.value
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn historical(path: &str) -> Option<&'static str> {
    HISTORICAL
        .iter()
        .map(|(prefix, _)| *prefix)
        .find(|prefix| path == *prefix || (prefix.ends_with('/') && path.starts_with(prefix)))
}

#[test]
fn every_tracked_rust_and_mbx_pin_matches_the_version_policy() -> Result<(), Box<dyn Error>> {
    let expected = Expected::new()?;
    let mut problems = Vec::new();
    let mut allowed: BTreeMap<&str, usize> = BTreeMap::new();
    let mut seen_forms = BTreeSet::new();
    let mut declared: BTreeMap<String, BTreeSet<&'static str>> = BTreeMap::new();
    for path in tracked()? {
        let file = Path::new(ROOT).join(&path);
        if !std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file()) {
            continue;
        }
        let bytes = std::fs::read(&file).map_err(|error| format!("{path}: {error}"))?;
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let mut sites = text_sites(&path, &text);
        match toml_sites(&path, &text) {
            Ok(found) => sites.extend(found),
            Err(error) => problems.push(format!("{path}: not valid TOML: {error}")),
        }
        if let Some(name) = sample_mise(&path) {
            declared.insert(
                name.to_owned(),
                sites.iter().map(|site| site.tool.name()).collect(),
            );
        }
        seen_forms.extend(sites.iter().map(|site| site.form));
        let wrong: Vec<(&Site, &str)> = sites
            .iter()
            .map(|site| (site, expected.value(&path, site.tool)))
            .filter(|(site, want)| site.value != *want)
            .collect();
        if wrong.is_empty() {
            continue;
        }
        match historical(&path) {
            Some(prefix) => *allowed.entry(prefix).or_default() += wrong.len(),
            None => problems.push(format!("{path}: {}", describe(&wrong))),
        }
    }
    for (prefix, reason) in HISTORICAL {
        assert!(!reason.is_empty(), "{prefix} has no reason");
        assert!(
            allowed.contains_key(prefix),
            "{prefix} is allowlisted but holds no stale pin; delete the entry"
        );
    }
    let missing: Vec<&&str> = FORMS
        .iter()
        .filter(|form| !seen_forms.contains(**form))
        .collect();
    assert!(
        missing.is_empty(),
        "no tracked file has the pin forms {missing:?}"
    );
    let without: Vec<&str> = expected
        .by_sample
        .keys()
        .map(String::as_str)
        .filter(|name| !declared.contains_key(*name))
        .collect();
    assert_eq!(
        without, SAMPLES_WITHOUT_MISE,
        "samples without view/mise.toml; list a new one in SAMPLES_WITHOUT_MISE only when its view has none"
    );
    for (name, tools) in &declared {
        for tool in [Tool::Rust, Tool::Mbx] {
            if !tools.contains(tool.name()) {
                problems.push(format!(
                    "sample {name}: view/mise.toml pins no {}",
                    tool.name()
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} problems with rust or mr-boxington pins against .velnor/version-policy.toml:\n{}",
        problems.len(),
        problems.join("\n")
    );
    Ok(())
}

#[test]
fn the_scanner_finds_every_known_form_and_allows_stable_only_in_the_build_job_form()
-> Result<(), Box<dyn Error>> {
    let workflow = "\
env:
  RUSTUP_TOOLCHAIN: stable
  RUSTUP_TOOLCHAIN: '9.1.1'
  RUSTUP_TOOLCHAIN: 'stable'
run: rustup toolchain install 9.1.2 --profile minimal
run: 'mise exec ''rust[mr_boxington=true]@9.1.3'' ''mr-boxington[workflow=release.yml@refs/heads/main]@v9.2.1'' -- cargo'
run: mise exec rust@9.1.4 mr-boxington@9.2.2
VELNOR_MISE_CONFIG: 'tools = { \"rust\" = { version = \"9.1.5\" }, \"mr-boxington\" = { version = \"v9.2.3\", workflow = \"w\" } }'
VELNOR_MISE_LOCK: 'tools = { \"rust\" = [ { version = \"9.1.6\", specifiers = [\"9.1.7\"] } ], \"mr-boxington\" = [ { version = \"9.2.4\" } ] }'
FROM rust:9.1.8-slim-trixie@sha256:abc AS build
";
    let mut found: Vec<(usize, &str, String)> = text_sites("a.yml", workflow)
        .into_iter()
        .map(|site| (site.line, site.form, site.value))
        .collect();
    found.sort();
    let mut want: Vec<(usize, &str, String)> = [
        (3, "RUSTUP_TOOLCHAIN", "9.1.1"),
        (4, "RUSTUP_TOOLCHAIN", "stable"),
        (5, "rustup toolchain install", "9.1.2"),
        (6, "exec pin", "9.1.3"),
        (6, "exec pin", "9.2.1"),
        (7, "exec pin", "9.1.4"),
        (7, "exec pin", "9.2.2"),
        (8, "VELNOR_MISE version", "9.1.5"),
        (8, "VELNOR_MISE version", "9.2.3"),
        (9, "VELNOR_MISE version", "9.1.6"),
        (9, "VELNOR_MISE specifiers", "9.1.7"),
        (9, "VELNOR_MISE version", "9.2.4"),
        (10, "image tag", "9.1.8"),
    ]
    .into_iter()
    .map(|(line, form, value)| (line, form, value.to_owned()))
    .collect();
    want.sort();
    assert_eq!(found, want);
    assert_eq!(text_sites("a.sh", "RUSTUP_TOOLCHAIN: stable\n").len(), 1);
    assert_eq!(text_sites("a.sh", "RUSTUP_TOOLCHAIN=stable\n").len(), 1);
    let lock = toml_sites(
        "x/mise.lock",
        "[[tools.rust]]\nversion = \"9.1.1\"\nspecifiers = [\"9.1.1\"]\n[[tools.mr-boxington]]\nversion = \"9.2.1\"\n",
    )?;
    assert_eq!(lock.len(), 3);
    let config = toml_sites(
        "x/mise.toml",
        "[tools]\nrust = { version = \"9.1.1\" }\n\"mr-boxington\" = \"v9.2.1\"\n",
    )?;
    assert_eq!(config.len(), 2);
    let channel = toml_sites("rust-toolchain.toml", "[toolchain]\nchannel = \"9.1.1\"\n")?;
    assert_eq!(channel.len(), 1);
    Ok(())
}
