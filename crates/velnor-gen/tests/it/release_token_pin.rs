// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Map, Value};
use velnor_gen::{Generated, expected_traced};
use velnor_model::{RepoPath, RepoView};
use velnor_workflows::reads_secret_in_value;

use crate::token_shapes::{
    Region, STEPS_FILE, Shape, Shapes, job_without_reviewed_shape, review_request,
    step_without_reviewed_shape, workflow_without_reviewed_shape,
};
use crate::token_identity::{
    changes_workspace, exports_runtime, holds_runtime_token, mints_a_token, revoke_condition, revoked_token,
};
use crate::yaml_tree::document;

pub(crate) const PRODUCER: &str = "private-sources";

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

pub(crate) fn mints(job: &Value) -> bool {
    steps(job).iter().any(mints_a_token)
}

pub(crate) fn is_secret_job(workflow: &Value, job: &Value) -> bool {
    job["secrets"] == "inherit"
        || mints(job)
        || [job, &workflow["env"]].into_iter().any(reads_secret_in_value)
}

pub(crate) fn secret_job_ids(workflow: &Value) -> Vec<String> {
    workflow["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, job)| is_secret_job(workflow, job))
        .map(|(id, _)| id.clone())
        .collect()
}

pub(crate) fn refuse_runtime_token_env(id: &str, workflow: &Value, job: &Value) -> Result<(), String> {
    if holds_runtime_token(&workflow["env"]) || holds_runtime_token(&job["env"]) {
        return Err(format!(
            "{id}: the job or workflow env holds ACTIONS_RUNTIME_TOKEN, which every step of the job, repository code included, would read"
        ));
    }
    Ok(())
}

fn refuse_foreign_revokes(id: &str, steps: &[Value], minted: &[&str]) -> Result<(), String> {
    match steps
        .iter()
        .find(|step| step["if"].as_str().and_then(revoked_token).is_some_and(|token| !minted.contains(&token)))
    {
        Some(step) => Err(format!("{id}: the step {} revokes a token that no mint of this job created", label(step))),
        None => Ok(()),
    }
}

pub(crate) fn layout(shapes: &Shapes, id: &str, steps: &[Value]) -> Result<Vec<Region>, String> {
    let mints: Vec<usize> = (0..steps.len()).filter(|&at| mints_a_token(&steps[at])).collect();
    let minted: Vec<&str> = mints.iter().filter_map(|&at| steps[at]["id"].as_str()).collect();
    refuse_foreign_revokes(id, steps, &minted)?;
    let exported = steps.iter().position(exports_runtime);
    let Some(&first) = mints.first() else {
        return Ok(vec![Region::Plain; steps.len()]);
    };
    let mut windows = Vec::new();
    let mut tokens: Vec<&str> = Vec::new();
    for &mint in &mints {
        let token = shapes
            .mint_token(&steps[mint])
            .ok_or_else(|| {
                format!(
                    "{id}: the step {} mints a token and has no reviewed mint shape: {}",
                    label(&steps[mint]),
                    review_request(STEPS_FILE, "the new mint shape with the role mint and the token equal to its id", &steps[mint])
                )
            })?;
        if steps[mint]["id"].as_str() != Some(token) {
            return Err(format!("{id}: the step {} mints the token {token} under another step id", label(&steps[mint])));
        }
        if tokens.contains(&token) {
            return Err(format!("{id}: the token {token} is minted twice"));
        }
        tokens.push(token);
        let revoke = (mint + 1..steps.len())
            .rev()
            .find(|&at| shapes.revokes(&steps[at], token))
            .ok_or_else(|| format!("{id}: the token {token} is never revoked by a reviewed revoke step of the form {}", revoke_condition(token)))?;
        if let Some(inside) = (mint + 1..=revoke).find(|&at| steps[at]["uses"].is_string()) {
            return Err(format!(
                "{id}: the step {} runs an action inside the window of the token {token}",
                label(&steps[inside])
            ));
        }
        windows.push((mint, revoke));
    }
    let end = windows.iter().map(|&(_, revoke)| revoke).max().unwrap_or(first);
    Ok((0..steps.len())
        .map(|at| {
            if exported.is_some_and(|export| at >= export) {
                Region::Exported
            } else if at < first {
                Region::Before
            } else if windows.iter().any(|&(mint, revoke)| (mint..=revoke).contains(&at)) {
                Region::Window
            } else if at < end {
                Region::Between
            } else {
                Region::After
            }
        })
        .collect())
}

pub(crate) fn without_steps(job: &Value) -> Value {
    let mut scope = job.clone();
    if let Some(map) = scope.as_object_mut() {
        map.remove("steps");
    }
    scope
}

pub(crate) fn workflow_parts(workflow: &Value) -> Value {
    let kept: Map<String, Value> = ["env", "defaults", "permissions"]
        .into_iter()
        .filter_map(|key| workflow.get(key).map(|value| (key.to_owned(), value.clone())))
        .collect();
    Value::Object(kept)
}

fn label(step: &Value) -> String {
    step["name"].as_str().or_else(|| step["id"].as_str()).unwrap_or("a step without a name").to_owned()
}

fn guarded(shapes: &Shapes, steps: &[Value], at: usize, shape: &Shape) -> bool {
    shape.requires_before.is_empty()
        || steps[..at]
            .iter()
            .rposition(|earlier| shape.requires_before.iter().any(|name| shapes.labelled(earlier, name)))
            .is_some_and(|guard| {
                steps[guard]["if"] == steps[at]["if"] && !steps[guard + 1..at].iter().any(changes_workspace)
            })
}

pub(crate) fn token_job_is_pinned_with(
    shapes: &Shapes,
    workflow: &Value,
    id: &str,
    job: &Value,
) -> Result<(), String> {
    refuse_runtime_token_env(id, workflow, job)?;
    let steps = steps(job);
    let parts = workflow_parts(workflow);
    let mints = mints(job);
    if !shapes.workflows.iter().any(|reviewed| reviewed.admits(&parts, mints)) {
        return Err(format!(
            "{id}: the workflow env, defaults and permissions match no reviewed shape: {}",
            workflow_without_reviewed_shape(shapes, &parts)
        ));
    }
    let scope = without_steps(job);
    let scopes = shapes.scopes(&scope, mints);
    if scopes.is_empty() {
        return Err(format!(
            "{id}: the job matches no reviewed shape: {}",
            job_without_reviewed_shape(shapes, &scope)
        ));
    }
    if let Some(step) = steps.iter().find(|step| shapes.matching(step).next().is_none()) {
        return Err(format!(
            "{id}: the step {} matches no reviewed shape: {}",
            label(step),
            step_without_reviewed_shape(shapes, step)
        ));
    }
    let regions = layout(shapes, id, steps)?;
    for (at, step) in steps.iter().enumerate() {
        let here: Vec<_> = shapes
            .matching(step)
            .filter(|shape| shape.jobs.iter().any(|name| scopes.contains(name.as_str())))
            .collect();
        if here.is_empty() {
            return Err(format!(
                "{id}: the step {} is reviewed, but not in the scope of this job",
                label(step)
            ));
        }
        let allowed: Vec<_> = here.into_iter().filter(|shape| shape.regions.contains(&regions[at])).collect();
        if allowed.is_empty() {
            return Err(format!(
                "{id}: the step {} is reviewed, but not for the {} region it sits in",
                label(step),
                regions[at].name()
            ));
        }
        if !allowed.iter().any(|shape| guarded(shapes, steps, at, shape)) {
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
    let ids = secret_job_ids(&rendered.workflow);
    for id in &ids {
        token_job_is_pinned_with(shapes, &rendered.workflow, id, &rendered.workflow["jobs"][id])?;
    }
    Ok(ids.len())
}

pub(crate) fn token_jobs_are_pinned(rendered: &Rendered) -> Result<usize, String> {
    token_jobs_are_pinned_with(Shapes::reviewed()?, rendered)
}
