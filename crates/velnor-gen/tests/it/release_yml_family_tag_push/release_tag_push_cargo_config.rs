// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::{HelperVersion, PRIVATE_HANDOFF_HELPER, RELEASE_WORKFLOW_PATH};

use super::tag_push_with_private_sources;
use crate::io_trust_window::{CHECKOUT, jobs, mints, reads_secret, steps, uses, verdict};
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
    can_write(workflow, job) || steps(job).iter().any(reads_secret)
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

pub(super) fn handoff_tag_push_holds_the_key_and_token_only_in_the_producer(
    helper: &str,
) -> Result<(), Box<dyn Error>> {
    let files = tag_push_with_private_sources(helper, true)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    verdict("tag-push-handoff", &document(text)?).map_err(Into::into)
}

pub(super) fn token_comes_before_untrusted_steps(config: &str, helper: &str) -> Result<(), Box<dyn Error>> {
    let files = tag_push_with_private_sources(helper, true)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    let workflow = document(text)?;
    let handoff = HelperVersion::new(helper)?.at_least(PRIVATE_HANDOFF_HELPER);
    let exempt = |id: &str, job: &Value| {
        id.starts_with("build-") || (handoff && steps(job).iter().any(mints))
    };
    assert_eq!(violations(&workflow, exempt)?, Vec::<String>::new());
    verdict(config, &workflow).map_err(|e| format!("{helper}: {e}").into())
}
