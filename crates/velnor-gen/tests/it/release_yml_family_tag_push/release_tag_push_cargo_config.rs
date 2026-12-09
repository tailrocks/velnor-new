// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::{HelperVersion, PRIVATE_HANDOFF_HELPER, RELEASE_WORKFLOW_PATH};

use super::tag_push_with_private_sources;
use crate::release_token_order::{
    CHECKOUT, builds_take_the_token_before_untrusted_steps, holds_secret, jobs,
    minters_take_the_token_before_untrusted_steps, private_mint, steps, uses,
};
use crate::yaml_tree::document;

const MISE_ACTION: &str = "jdx/mise-action";

fn can_write(workflow: &Value, job: &Value) -> bool {
    let permissions = if job.get("permissions").is_some() {
        &job["permissions"]
    } else {
        &workflow["permissions"]
    };
    match permissions {
        Value::Object(map) => map
            .values()
            .any(|access| !matches!(access.as_str(), Some("read" | "none"))),
        Value::String(access) => access != "read-all",
        _ => false,
    }
}

fn holds_authority(workflow: &Value, job: &Value) -> bool {
    can_write(workflow, job) || steps(job).iter().any(holds_secret)
}

fn runs_release_plz(workflow: &Value) -> bool {
    ["release-pr", "tag"]
        .iter()
        .any(|id| workflow["jobs"].get(*id).is_some())
}

fn violations(
    workflow: &Value,
    exempt: impl Fn(&str, &Value) -> bool,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for (id, job) in jobs(workflow)? {
        if exempt(id, job) || !holds_authority(workflow, job) {
            continue;
        }
        for step in steps(job) {
            if uses(step, CHECKOUT) || uses(step, MISE_ACTION) {
                found.push(format!("{id}: {}", step["uses"]));
            }
        }
    }
    Ok(found)
}

pub(super) fn holders_without_release_plz(
    workflow_text: &str,
) -> Result<Option<usize>, Box<dyn Error>> {
    let workflow = document(workflow_text)?;
    if runs_release_plz(&workflow) {
        return Ok(None);
    }
    assert_eq!(violations(&workflow, |_, _| false)?, Vec::<String>::new());
    Ok(Some(
        jobs(&workflow)?
            .values()
            .filter(|job| holds_authority(&workflow, job))
            .count(),
    ))
}

pub(super) fn token_comes_before_untrusted_steps(helper: &str) -> Result<(), Box<dyn Error>> {
    let files = tag_push_with_private_sources(helper, true)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    let workflow = document(text)?;
    // Below the hand-off helper the build jobs take the token themselves. From it on they hold no
    // token and the hand-off producer takes it instead, and that producer checks out before it
    // mints, which the minter ordering check covers.
    let handoff = HelperVersion::new(helper)?.at_least(PRIVATE_HANDOFF_HELPER);
    let exempt = |id: &str, job: &Value| {
        id.starts_with("build-") || (handoff && steps(job).iter().any(private_mint))
    };
    assert_eq!(violations(&workflow, exempt)?, Vec::<String>::new());
    let checked = if handoff {
        minters_take_the_token_before_untrusted_steps(&workflow)
    } else {
        builds_take_the_token_before_untrusted_steps(&workflow)
    };
    checked.map_err(|e| format!("{helper}: {e}").into())
}
