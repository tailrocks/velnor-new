// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::RELEASE_WORKFLOW_PATH;

use super::tag_push_view;
use crate::release_token_order::{
    BUILD, CHECKOUT, MISE_ACTION, builds_take_the_token_before_untrusted_steps, holds_secret, jobs,
    runs_action, steps,
};
use crate::release_token_pin::rendered_view;
use crate::yaml_tree::document;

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

fn violations(workflow: &Value, skip_builds: bool) -> Result<Vec<String>, Box<dyn Error>> {
    let mut found = Vec::new();
    for (id, job) in jobs(workflow)? {
        if (skip_builds && (id == BUILD || id == "private-sources")) || !holds_authority(workflow, job) {
            continue;
        }
        for step in steps(job) {
            if runs_action(step, CHECKOUT) || runs_action(step, MISE_ACTION) {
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
    assert_eq!(violations(&workflow, false)?, Vec::<String>::new());
    Ok(Some(
        jobs(&workflow)?
            .values()
            .filter(|job| holds_authority(&workflow, job))
            .count(),
    ))
}

pub(super) fn handoff_tag_push_holds_the_key_and_token_only_in_the_producer(
    helper: &str,
) -> Result<(), Box<dyn Error>> {
    let view = tag_push_view(helper, true)?;
    crate::release_token_order::handoff_holds_the_key_and_token_only_in_the_private_sources_job(
        &rendered_view(&view, &RELEASE_WORKFLOW_PATH)?,
    )
}

pub(super) fn token_comes_before_untrusted_steps(helper: &str) -> Result<(), Box<dyn Error>> {
    let view = tag_push_view(helper, true)?;
    let rendered = rendered_view(&view, &RELEASE_WORKFLOW_PATH)?;
    assert_eq!(violations(&rendered.workflow, true)?, Vec::<String>::new());
    builds_take_the_token_before_untrusted_steps(&rendered)
        .map_err(|e| format!("{helper}: {e}").into())
}
