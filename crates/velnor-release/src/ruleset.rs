// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fmt;

use serde_json::{Value, json};

use crate::plan::ReleasePlan;
use crate::tag::PACKAGE_WILDCARD;

pub const DEFAULT_RELEASE_APP_SLUG: &str = "velnor-release";
pub const RELEASE_APP_ID: u64 = 5_762_496;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesetNeedsDefaultApp {
    pub slug: String,
}

impl fmt::Display for RulesetNeedsDefaultApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the release tag rulesets name the {DEFAULT_RELEASE_APP_SLUG} App as their bypass actor, but .velnor/release.toml sets release_app_slug {:?}",
            self.slug
        )
    }
}

impl std::error::Error for RulesetNeedsDefaultApp {}

const CREATION_RULESET: &str = "release-tags";
const IMMUTABLE_RULESET: &str = "release-tags-immutable";
const VERSION_PLACEHOLDER: &str = "{{ version }}";

#[must_use]
pub fn ruleset_ref(pattern: &str) -> String {
    format!(
        "refs/tags/{}",
        pattern
            .replace(VERSION_PLACEHOLDER, "*")
            .replace(PACKAGE_WILDCARD, "*")
    )
}

#[must_use]
pub fn ruleset_refs(plan: &ReleasePlan) -> BTreeSet<String> {
    plan.roots
        .iter()
        .flat_map(|root| {
            root.packages
                .iter()
                .map(|(_, pattern)| pattern)
                .chain(&root.workspace_tags)
        })
        .map(|pattern| ruleset_ref(pattern.as_str()))
        .collect()
}

pub fn ruleset_json(plan: &ReleasePlan) -> Result<String, RulesetNeedsDefaultApp> {
    Ok(rulesets(plan)?
        .iter()
        .flat_map(|ruleset| [ruleset.to_string(), "\n".to_owned()])
        .collect())
}

pub fn ruleset_drift(
    plan: &ReleasePlan,
    live: &str,
) -> Result<Vec<String>, RulesetNeedsDefaultApp> {
    let wanted = rulesets(plan)?;
    let Ok(Value::Array(live)) = serde_json::from_str::<Value>(live) else {
        return Ok(vec!["the live rulesets are not a JSON array".to_owned()]);
    };
    Ok(wanted
        .iter()
        .flat_map(|wanted| {
            let name = wanted["name"].as_str().unwrap_or_default();
            match live.iter().find(|found| found["name"] == wanted["name"]) {
                None => vec![format!("{name}: the ruleset does not exist")],
                Some(found) => ["target", "enforcement"]
                    .iter()
                    .filter(|key| found[**key] != wanted[**key])
                    .map(|key| format!("{name}: {key} differs"))
                    .chain(differs(
                        name,
                        "refs",
                        refs(found).as_ref(),
                        refs(wanted).as_ref(),
                    ))
                    .chain(differs(
                        name,
                        "rules",
                        rule_types(found).as_ref(),
                        rule_types(wanted).as_ref(),
                    ))
                    .chain(differs(
                        name,
                        "bypass_actors",
                        bypass(found).as_ref(),
                        bypass(wanted).as_ref(),
                    ))
                    .collect(),
            }
        })
        .collect())
}

fn differs(
    name: &str,
    what: &str,
    live: Option<&BTreeSet<String>>,
    wanted: Option<&BTreeSet<String>>,
) -> Option<String> {
    (live != wanted).then(|| {
        let show = |set: Option<&BTreeSet<String>>| {
            set.map_or_else(|| "unreadable".to_owned(), |set| format!("{set:?}"))
        };
        format!(
            "{name}: {what} differ: live {}, expected {}",
            show(live),
            show(wanted)
        )
    })
}

fn strings(value: &Value) -> Option<BTreeSet<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn refs(ruleset: &Value) -> Option<BTreeSet<String>> {
    let ref_name = &ruleset["conditions"]["ref_name"];
    let include = strings(&ref_name["include"])?;
    let exclude = strings(&ref_name["exclude"])?;
    Some(
        include
            .into_iter()
            .map(|pattern| format!("include {pattern}"))
            .chain(
                exclude
                    .into_iter()
                    .map(|pattern| format!("exclude {pattern}")),
            )
            .collect(),
    )
}

fn rule_types(ruleset: &Value) -> Option<BTreeSet<String>> {
    ruleset["rules"]
        .as_array()?
        .iter()
        .map(|rule| rule["type"].as_str().map(str::to_owned))
        .collect()
}

fn bypass(ruleset: &Value) -> Option<BTreeSet<String>> {
    ruleset["bypass_actors"]
        .as_array()?
        .iter()
        .map(|actor| {
            Some(format!(
                "{} {} {}",
                actor["actor_type"].as_str()?,
                actor["actor_id"],
                actor["bypass_mode"].as_str()?
            ))
        })
        .collect()
}

fn rulesets(plan: &ReleasePlan) -> Result<Vec<Value>, RulesetNeedsDefaultApp> {
    if plan.app_slug() != DEFAULT_RELEASE_APP_SLUG {
        return Err(RulesetNeedsDefaultApp {
            slug: plan.app_slug().to_owned(),
        });
    }
    let include = ruleset_refs(plan);
    let conditions = json!({ "ref_name": { "include": include, "exclude": [] } });
    let creation = json!({
        "name": CREATION_RULESET,
        "target": "tag",
        "enforcement": "active",
        "conditions": conditions,
        "rules": [{ "type": "creation" }],
        "bypass_actors": [{
            "actor_id": RELEASE_APP_ID,
            "actor_type": "Integration",
            "bypass_mode": "always"
        }]
    });
    let immutable = json!({
        "name": IMMUTABLE_RULESET,
        "target": "tag",
        "enforcement": "active",
        "conditions": conditions,
        "rules": [{ "type": "update" }, { "type": "deletion" }],
        "bypass_actors": []
    });
    Ok(vec![creation, immutable])
}
