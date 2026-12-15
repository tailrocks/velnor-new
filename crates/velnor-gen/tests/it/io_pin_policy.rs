// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use velnor_model::MBX_ACTION_RELEASE;
use velnor_render::{release_toolchain, rendered_pins};

use crate::exemption_rules::{Limits, check, policy_bound, semver};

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
        if pin.helper_floor.is_none() && entry.sha != pin.commit {
            problems.push(format!(
                "{}: the renderer emits {} but the policy records {} ({})",
                pin.action, pin.commit, entry.sha, entry.version
            ));
        }
        if pin.helper_floor.is_none()
            && let Some(tag) = pin.tag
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

pub(crate) struct Exemption {
    pub(crate) tool: String,
    pub(crate) version: String,
    pub(crate) below_helper: (u64, u64, u64),
    pub(crate) mbx_remote: String,
}

fn policy() -> Result<toml::Table, Box<dyn Error>> {
    Ok(toml::from_str(&std::fs::read_to_string(POLICY)?)?)
}

fn exemption_table(doc: &toml::Table, name: &str) -> Result<toml::Table, Box<dyn Error>> {
    doc.get("exemptions")
        .and_then(toml::Value::as_table)
        .and_then(|exemptions| exemptions.get(name))
        .and_then(toml::Value::as_table)
        .cloned()
        .ok_or_else(|| format!("version-policy.toml has no [exemptions.{name}]").into())
}

fn field<'a>(table: &'a toml::Table, name: &str, key: &str) -> Result<&'a str, Box<dyn Error>> {
    table
        .get(key)
        .and_then(toml::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("[exemptions.{name}] has no {key}").into())
}

pub(crate) fn policy_exemption() -> Result<Exemption, Box<dyn Error>> {
    let name = "mbx-action-release";
    let table = exemption_table(&policy()?, name)?;
    Ok(Exemption {
        tool: field(&table, name, "tool")?.to_owned(),
        version: field(&table, name, "version")?.to_owned(),
        below_helper: semver(field(&table, name, "below_helper")?)?,
        mbx_remote: field(&table, name, "mbx_remote")?.to_owned(),
    })
}

#[test]
fn every_exemption_meets_the_rules_of_its_class() -> Result<(), Box<dyn Error>> {
    let doc = policy()?;
    let exemptions = doc
        .get("exemptions")
        .and_then(toml::Value::as_table)
        .ok_or("version-policy.toml has no [exemptions]")?;
    assert_ne!(exemptions.len(), 0);
    let max_days = doc
        .get("max_exception_days")
        .and_then(toml::Value::as_integer)
        .ok_or("version-policy.toml has no max_exception_days")?;
    policy_bound(max_days)?;
    let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let limits = Limits {
        today: i64::try_from(seconds.as_secs() / 86_400)?,
        max_hold_days: max_days,
        helper_minimum: velnor_model::helper_gates::HELPER_MINIMUM.first(),
    };
    for (name, value) in exemptions {
        let table = value
            .as_table()
            .ok_or_else(|| format!("[exemptions.{name}] is not a table"))?;
        check(name, table, &limits)?;
    }
    Ok(())
}

#[test]
fn the_mbx_exemption_in_the_policy_names_the_release_the_generator_installs()
-> Result<(), Box<dyn Error>> {
    let exemption = policy_exemption()?;
    assert_eq!(exemption.tool, "mr-boxington");
    assert_eq!(exemption.version, MBX_ACTION_RELEASE);
    assert_eq!(exemption.mbx_remote, "github-actions");
    Ok(())
}

#[test]
fn the_release_toolchain_is_the_policy_rust() -> Result<(), Box<dyn Error>> {
    let doc = policy()?;
    let rust = doc
        .get("tools")
        .and_then(|tools| tools.get("rust"))
        .and_then(toml::Value::as_str)
        .ok_or("version-policy.toml [tools] pins no rust")?;
    assert_eq!(release_toolchain(), rust);
    Ok(())
}
