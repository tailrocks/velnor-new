// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Map, Value};
use velnor_gen::{Generated, expected_traced};
use velnor_model::{RepoPath, RepoView};

use crate::release_expression::{
    expressions, names_key_secret, names_step, names_token_output, secrets_named,
};
use crate::token_shapes::{
    Region, Role, Shapes, job_without_reviewed_shape, step_without_reviewed_shape,
    workflow_without_reviewed_shape,
};
use crate::yaml_tree::document;

pub(crate) const CHECKOUT: &str = "actions/checkout";
pub(crate) const PRODUCER: &str = "private-sources";
const APP_TOKEN: &str = "actions/create-github-app-token";

#[derive(Clone)]
pub(crate) struct Rendered {
    pub(crate) workflow: Value,
}

pub(crate) fn rendered_of(generated: &Generated, path: &RepoPath) -> Result<Rendered, Box<dyn Error>> {
    let text = generated.files.get(path).ok_or("the workflow was not rendered")?;
    Ok(Rendered {
        workflow: document(text)?,
    })
}

pub(crate) fn rendered_view(view: &RepoView, path: &RepoPath) -> Result<Rendered, Box<dyn Error>> {
    rendered_of(&expected_traced(view)?, path)
}

pub(crate) fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn uses(step: &Value, action: &str) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|used| used.split('@').next() == Some(action))
}

pub(crate) fn mints(step: &Value) -> bool {
    uses(step, APP_TOKEN) || step["run"].as_str().is_some_and(|run| run.contains("app-token"))
}

fn consumes(step: &Value, token: &str) -> bool {
    expressions(step).iter().any(|tokens| names_step(tokens, token))
}

fn key_secrets(workflow: &Value) -> Vec<String> {
    workflow["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, job)| steps(job))
        .filter(|step| mints(step))
        .flat_map(expressions)
        .flat_map(|tokens| secrets_named(&tokens))
        .collect()
}

fn holds_key(value: &Value, keys: &[String]) -> bool {
    expressions(value).iter().any(|tokens| names_key_secret(tokens, keys))
}

fn holds_token(value: &Value) -> bool {
    expressions(value).iter().any(|tokens| names_token_output(tokens))
}

fn is_token_job(workflow: &Value, job: &Value) -> bool {
    let keys = key_secrets(workflow);
    job["secrets"] == "inherit"
        || steps(job).iter().any(mints)
        || [job, &workflow["env"]]
            .into_iter()
            .any(|scope| holds_key(scope, &keys) || holds_token(scope))
}

pub(crate) fn is_token_job_of(workflow: &Value, id: &str) -> bool {
    workflow["jobs"].get(id).is_some_and(|job| is_token_job(workflow, job))
}

pub(crate) struct Layout {
    pub(crate) regions: Vec<Region>,
    pub(crate) revokers: Vec<usize>,
}

pub(crate) fn layout(id: &str, steps: &[Value]) -> Result<Layout, String> {
    let mints: Vec<usize> = (0..steps.len()).filter(|&at| mints(&steps[at])).collect();
    let first = *mints.first().ok_or_else(|| format!("{id}: no step mints a token"))?;
    let mut windows = Vec::new();
    for &mint in &mints {
        let token = steps[mint]["id"]
            .as_str()
            .ok_or_else(|| format!("{id}: a mint step has no id"))?;
        let last = steps
            .iter()
            .rposition(|step| consumes(step, token))
            .filter(|&last| last > mint)
            .ok_or_else(|| format!("{id}: nothing consumes the token of {token}"))?;
        windows.push((mint, last));
    }
    let end = windows.iter().map(|&(_, last)| last).max().unwrap_or(first);
    let regions = (0..steps.len())
        .map(|at| {
            if at < first {
                Region::Before
            } else if windows.iter().any(|&(mint, last)| (mint..=last).contains(&at)) {
                Region::Window
            } else if at < end {
                Region::Between
            } else {
                Region::After
            }
        })
        .collect();
    Ok(Layout {
        regions,
        revokers: windows.iter().map(|&(_, last)| last).collect(),
    })
}

fn without_steps(job: &Value) -> Value {
    let mut scope = job.clone();
    if let Some(map) = scope.as_object_mut() {
        map.remove("steps");
    }
    scope
}

fn workflow_parts(workflow: &Value) -> Value {
    let kept: Map<String, Value> = ["env", "defaults"]
        .into_iter()
        .filter_map(|key| workflow.get(key).map(|value| (key.to_owned(), value.clone())))
        .collect();
    Value::Object(kept)
}

fn label(step: &Value) -> String {
    step["name"].as_str().or_else(|| step["id"].as_str()).unwrap_or("a step without a name").to_owned()
}

pub(crate) fn token_job_is_pinned_with(
    shapes: &Shapes,
    workflow: &Value,
    id: &str,
    job: &Value,
) -> Result<(), String> {
    let parts = workflow_parts(workflow);
    if !shapes.workflows.contains(&parts) {
        return Err(format!(
            "{id}: the workflow env and defaults match no reviewed shape: {}",
            workflow_without_reviewed_shape(shapes, &parts)
        ));
    }
    let scope = without_steps(job);
    if !shapes.jobs.contains(&scope) {
        return Err(format!(
            "{id}: the job matches no reviewed shape: {}",
            job_without_reviewed_shape(shapes, &scope)
        ));
    }
    let steps = steps(job);
    if let Some(step) = steps.iter().find(|step| shapes.matching(step).next().is_none()) {
        return Err(format!(
            "{id}: the step {} matches no reviewed shape: {}",
            label(step),
            step_without_reviewed_shape(shapes, step)
        ));
    }
    let layout = layout(id, steps)?;
    for (at, step) in steps.iter().enumerate() {
        let region = layout.regions[at];
        let allowed: Vec<_> = shapes
            .matching(step)
            .filter(|shape| shape.regions.contains(&region))
            .collect();
        if allowed.is_empty() {
            return Err(format!(
                "{id}: the step {} is reviewed, but not for the {} region it sits in",
                label(step),
                region.name()
            ));
        }
        if mints(step) && !allowed.iter().any(|shape| shape.role == Some(Role::Mint)) {
            return Err(format!("{id}: the step {} mints a token without a reviewed mint shape", label(step)));
        }
        if layout.revokers.contains(&at) && !allowed.iter().any(|shape| shape.role == Some(Role::Revoke)) {
            return Err(format!(
                "{id}: the token is last used by {}, which is not a reviewed revoke step",
                label(step)
            ));
        }
        let required_met = |shape: &&crate::token_shapes::Shape| {
            shape.requires_before.is_empty()
                || steps[..at].iter().any(|earlier| {
                    shapes.matching(earlier).any(|guard| {
                        guard.label.as_ref().is_some_and(|name| shape.requires_before.contains(name))
                    })
                })
        };
        if !allowed.iter().any(required_met) {
            return Err(format!(
                "{id}: the step {} runs without the reviewed step that must precede it",
                label(step)
            ));
        }
    }
    Ok(())
}

pub(crate) fn token_job_is_pinned(workflow: &Value, id: &str, job: &Value) -> Result<(), String> {
    token_job_is_pinned_with(Shapes::reviewed()?, workflow, id, job)
}

pub(crate) fn token_jobs_are_pinned_with(shapes: &Shapes, rendered: &Rendered) -> Result<usize, String> {
    let jobs = rendered.workflow["jobs"].as_object().ok_or("no jobs")?;
    let mut checked = 0;
    for (id, job) in jobs.iter().filter(|(_, job)| is_token_job(&rendered.workflow, job)) {
        token_job_is_pinned_with(shapes, &rendered.workflow, id, job)?;
        checked += 1;
    }
    Ok(checked)
}

pub(crate) fn token_jobs_are_pinned(rendered: &Rendered) -> Result<usize, String> {
    token_jobs_are_pinned_with(Shapes::reviewed()?, rendered)
}
