// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use velnor_model::MBX_ACTION_RELEASE;
use velnor_render::rendered_pins;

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

fn parse_semver(version: &str) -> Result<(u64, u64, u64), Box<dyn Error>> {
    let parts = version
        .split('.')
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()?;
    match parts.as_slice() {
        [major, minor, patch] => Ok((*major, *minor, *patch)),
        _ => Err(format!("{version} is not X.Y.Z").into()),
    }
}

struct Exemption {
    tool: String,
    version: String,
    below_helper: (u64, u64, u64),
    mbx_remote: String,
}

fn policy_exemption() -> Result<Exemption, Box<dyn Error>> {
    let text = std::fs::read_to_string(POLICY)?;
    let doc: toml::Table = toml::from_str(&text)?;
    let table = doc
        .get("exemptions")
        .and_then(toml::Value::as_table)
        .and_then(|exemptions| exemptions.get("mbx-action-release"))
        .and_then(toml::Value::as_table)
        .ok_or("version-policy.toml has no [exemptions.mbx-action-release]")?;
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("[exemptions.mbx-action-release] has no {key}"))
    };
    Ok(Exemption {
        tool: field("tool")?.to_owned(),
        version: field("version")?.to_owned(),
        below_helper: parse_semver(field("below_helper")?)?,
        mbx_remote: field("mbx_remote")?.to_owned(),
    })
}

fn helper_gate(name: &str) -> Result<u64, Box<dyn Error>> {
    let gates = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/helper-gates.tsv"
    ))?;
    let patch = gates
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('\t')?.split('\t').next())
        .ok_or_else(|| format!("helper-gates.tsv has no {name}"))?;
    Ok(patch.parse()?)
}

#[test]
fn the_mbx_exemption_in_the_policy_is_the_one_the_generator_enforces() -> Result<(), Box<dyn Error>>
{
    let exemption = policy_exemption()?;
    assert_eq!(exemption.tool, "mr-boxington");
    assert_eq!(exemption.version, MBX_ACTION_RELEASE);
    assert_eq!(exemption.below_helper, (0, 1, helper_gate("MBX_PIN_HELPER")?));
    assert_eq!(exemption.mbx_remote, "github-actions");
    Ok(())
}
