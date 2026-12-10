// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use velnor_model::{MBX_ACTION_RELEASE, RepoPath};
use velnor_render::rendered_pins;
use velnor_rust::{DetectError, MBX_PIN_HELPER};

use crate::golden::{files_under, sample_dirs, samples};

const POLICY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../.velnor/version-policy.toml"
);
const RENDER_SRC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../velnor-render/src");

#[derive(Debug)]
struct PolicyAction {
    name: String,
    version: String,
    sha: String,
    eligible_on: Option<String>,
}

fn policy_actions() -> Result<Vec<PolicyAction>, Box<dyn Error>> {
    let text = std::fs::read_to_string(POLICY)?;
    let doc: toml::Table = toml::from_str(&text)?;
    let entries = doc
        .get("actions")
        .and_then(toml::Value::as_array)
        .ok_or("version-policy.toml has no [[actions]] entries")?;
    let mut actions = Vec::new();
    for entry in entries {
        let table = entry.as_table().ok_or("[[actions]] entry is not a table")?;
        let field = |key: &str| {
            table
                .get(key)
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        };
        actions.push(PolicyAction {
            name: field("name").ok_or("[[actions]] entry has no name")?,
            version: field("version").ok_or("[[actions]] entry has no version")?,
            sha: field("sha").ok_or("[[actions]] entry has no sha")?,
            eligible_on: field("eligible_on"),
        });
    }
    Ok(actions)
}

/// Every 40-character hex word in the source. A commit pin is always a full SHA.
fn commit_literals(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_hexdigit())
        .filter(|word| word.len() == 40)
}

#[test]
fn rendered_action_pins_match_the_version_policy() -> Result<(), Box<dyn Error>> {
    let policy = policy_actions()?;
    let mut problems = Vec::new();
    for pin in rendered_pins() {
        let Some(entry) = policy.iter().find(|entry| entry.name == pin.action) else {
            problems.push(format!(
                "{}@{}: no [[actions]] entry in .velnor/version-policy.toml",
                pin.action, pin.commit
            ));
            continue;
        };
        if entry.sha != pin.commit {
            problems.push(format!(
                "{}: the renderer emits {} but the policy records {} ({})",
                pin.action, pin.commit, entry.sha, entry.version
            ));
        }
        if let Some(tag) = pin.tag
            && tag != entry.version
        {
            problems.push(format!(
                "{}: the renderer records {tag} but the policy records {} ({})",
                pin.action, entry.version, entry.sha
            ));
        }
    }
    assert!(
        problems.is_empty(),
        "rendered action pins disagree with .velnor/version-policy.toml:\n{}",
        problems.join("\n")
    );
    Ok(())
}

#[test]
fn every_commit_literal_in_the_renderer_is_a_listed_pin() -> Result<(), Box<dyn Error>> {
    let listed: BTreeSet<&str> = rendered_pins().iter().map(|pin| pin.commit).collect();
    let mut unlisted = BTreeSet::new();
    for entry in std::fs::read_dir(RENDER_SRC)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        for literal in commit_literals(&text) {
            if !listed.contains(literal) {
                let file = path.file_name().unwrap_or_default().to_string_lossy();
                unlisted.insert(format!("{file}: {literal}"));
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "commit literals in velnor-render that rendered_pins() does not list \
         (add them to crates/velnor-render/src/rendered_pins.rs):\n{}",
        unlisted.into_iter().collect::<Vec<_>>().join("\n")
    );
    Ok(())
}

#[test]
fn version_policy_entries_are_unique_full_shas_with_iso_eligible_dates()
-> Result<(), Box<dyn Error>> {
    let policy = policy_actions()?;
    let names: BTreeSet<&str> = policy.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names.len(), policy.len(), "duplicate [[actions]] name");
    for entry in &policy {
        assert!(
            entry.sha.len() == 40 && entry.sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "{} sha is not a full commit: {}",
            entry.name,
            entry.sha
        );
        if let Some(date) = &entry.eligible_on {
            let shape = date.len() == 10
                && date.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                });
            assert!(
                shape,
                "{} eligible_on must be YYYY-MM-DD: {date}",
                entry.name
            );
        }
    }
    Ok(())
}

pub(crate) fn policy_tool(name: &str) -> Result<String, Box<dyn Error>> {
    let text = std::fs::read_to_string(POLICY)?;
    let doc: toml::Table = toml::from_str(&text)?;
    doc.get("tools")
        .and_then(toml::Value::as_table)
        .and_then(|tools| tools.get(name))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("version-policy.toml [tools] pins no {name}").into())
}

fn toml_file(
    files: &BTreeMap<RepoPath, Vec<u8>>,
    path: &str,
) -> Result<Option<toml::Table>, Box<dyn Error>> {
    let Some(bytes) = files.get(&RepoPath::new(path)?) else {
        return Ok(None);
    };
    Ok(Some(std::str::from_utf8(bytes)?.parse()?))
}

type Semver = (u64, u64, u64);

fn helper_version(files: &BTreeMap<RepoPath, Vec<u8>>) -> Result<Option<Semver>, Box<dyn Error>> {
    let Some(lock) = toml_file(files, ".velnor/rust-ci.lock")? else {
        return Ok(None);
    };
    let version = lock
        .get("version")
        .and_then(toml::Value::as_str)
        .ok_or("rust-ci.lock has no version")?;
    let parts = version
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    match parts.as_slice() {
        [major, minor, patch] => Ok(Some((*major, *minor, *patch))),
        _ => Err(format!("rust-ci.lock version {version} is not X.Y.Z").into()),
    }
}

fn expected_mbx(
    files: &BTreeMap<RepoPath, Vec<u8>>,
    policy: &str,
) -> Result<String, Box<dyn Error>> {
    let remote = toml_file(files, ".velnor/rust-ci.toml")?.and_then(|config| {
        config
            .get("cache")?
            .get("mbx_remote")?
            .as_str()
            .map(str::to_owned)
    });
    let helper_reads_policy = helper_version(files)?.is_some_and(|helper| helper >= MBX_PIN_HELPER);
    if remote.as_deref() == Some("github-actions") && !helper_reads_policy {
        Ok(MBX_ACTION_RELEASE.to_owned())
    } else {
        Ok(policy.to_owned())
    }
}

#[test]
fn sample_rust_and_mbx_pins_match_the_version_policy() -> Result<(), Box<dyn Error>> {
    let rust = policy_tool("rust")?;
    let mbx = policy_tool("mr-boxington")?;
    let mut checked = 0;
    let mut problems = Vec::new();
    for sample in sample_dirs(&samples())? {
        let files = files_under(&sample.join("view"))?;
        let pins = match velnor_rust::tool_pins(&files) {
            Ok(pins) => pins,
            Err(DetectError::MiseRequired { .. }) => continue,
            Err(error) => return Err(format!("{}: {error}", sample.display()).into()),
        };
        let mbx_expected = expected_mbx(&files, &mbx)?;
        for (tool, expected) in [
            ("rust", rust.as_str()),
            ("mr-boxington", mbx_expected.as_str()),
        ] {
            let Some(pin) = pins.tools.get(tool) else {
                continue;
            };
            for request in &pin.requested {
                checked += 1;
                if request.version.trim_start_matches('v') != expected {
                    problems.push(format!(
                        "{}: {tool} is pinned {} but the sample must pin {expected}",
                        sample.display(),
                        request.version
                    ));
                }
            }
        }
    }
    assert_ne!(checked, 0, "no sample pins rust or mr-boxington");
    assert!(
        problems.is_empty(),
        "sample pins disagree with .velnor/version-policy.toml:\n{}",
        problems.join("\n")
    );
    Ok(())
}
